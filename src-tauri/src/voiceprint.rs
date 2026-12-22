use crate::storage::{app_data_dir, atomic_write_json, read_json_or_default};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::f32::consts::PI;
use std::path::PathBuf;
use uuid::Uuid;

const SAMPLE_RATE: f32 = 16000.0;
const FRAME_LEN: usize = 400; // 25ms @ 16kHz
const HOP_LEN: usize = 160;   // 10ms @ 16kHz
const NUM_BANDS: usize = 24;
const EMBED_DIM: usize = NUM_BANDS * 2 + 4; // log-mel bands mean+std + zcr/centroid/energy/flatness

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceprintProfile {
    pub id: String,
    pub label: String,
    pub created_at: String,
    pub embedding: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceprintSummary {
    pub id: String,
    pub label: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct SpeakerDecision {
    pub role: String,               // "interviewer" | "candidate"
    pub similarity: f32,            // 0.0 ~ 1.0
    pub source: String,             // "voiceprint" | "cluster" | "fallback"
    pub speaker_label: Option<String>,
}

/// 滚动 16kHz mono i16 PCM 环形缓冲区，按流绝对毫秒偏移切片
pub struct AudioRingBuffer {
    max_samples: usize,
    start_sample: usize,
    samples: VecDeque<i16>,
}

impl AudioRingBuffer {
    pub fn new(max_seconds: usize) -> Self {
        let max_samples = max_seconds * 16000;
        Self {
            max_samples,
            start_sample: 0,
            samples: VecDeque::with_capacity(max_samples.min(16000 * 30)),
        }
    }

    pub fn append_le_bytes(&mut self, pcm_bytes: &[u8]) {
        for &chunk in pcm_bytes.as_chunks::<2>().0 {
            let s = i16::from_le_bytes(chunk);
            self.samples.push_back(s);
        }
        if self.samples.len() > self.max_samples {
            let drop_n = self.samples.len() - self.max_samples;
            self.samples.drain(..drop_n);
            self.start_sample += drop_n;
        }
    }

    pub fn slice_ms(&self, begin_ms: u64, end_ms: u64, pad_ms: u64) -> Vec<i16> {
        let s0 = (begin_ms.saturating_sub(pad_ms) as usize) * 16;
        let s1 = ((end_ms + pad_ms) as usize) * 16;
        let rel0 = s0.saturating_sub(self.start_sample);
        let rel1 = s1.saturating_sub(self.start_sample).min(self.samples.len());
        if rel1 <= rel0 {
            return Vec::new();
        }
        self.samples.range(rel0..rel1).copied().collect()
    }
}

fn l2_normalize(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

pub fn cosine_sim(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na < 1e-8 || nb < 1e-8 {
        return 0.0;
    }
    (dot / (na * nb)).clamp(-1.0, 1.0)
}

fn hz_to_mel(hz: f32) -> f32 {
    2595.0 * (1.0 + hz / 700.0).log10()
}

fn mel_to_hz(mel: f32) -> f32 {
    700.0 * (10.0_f32.powf(mel / 2595.0) - 1.0)
}

/// 纯 Rust 轻量声纹嵌入：跳过静音帧，提取 24 维 Mel 滤波器组对数能量均值/标准差 + 过零率/谱质心/平坦度
pub fn extract_embedding(pcm: &[i16]) -> Option<Vec<f32>> {
    if pcm.len() < 1600 * 3 {
        // 少于 0.3s 的短促语气词不做声纹判断
        return None;
    }

    // 预加重 + 归一化
    let mut sig = Vec::with_capacity(pcm.len());
    let mut prev = 0.0f32;
    for &s in pcm {
        let cur = s as f32 / 32768.0;
        sig.push(cur - 0.97 * prev);
        prev = cur;
    }

    // 计算全局能量阈值做简易 VAD（去除静音帧）
    let mut frame_energies = Vec::new();
    let mut pos = 0;
    while pos + FRAME_LEN <= sig.len() {
        let e: f32 = sig[pos..pos + FRAME_LEN].iter().map(|x| x * x).sum::<f32>() / FRAME_LEN as f32;
        frame_energies.push(e);
        pos += HOP_LEN;
    }
    if frame_energies.is_empty() {
        return None;
    }
    let mean_e = frame_energies.iter().sum::<f32>() / frame_energies.len() as f32;
    let vad_thresh = (mean_e * 0.12).max(1e-6);

    // 24 个 Mel 中心频率（80Hz ~ 7200Hz）
    let mel_min = hz_to_mel(80.0);
    let mel_max = hz_to_mel(7200.0);
    let mut center_freqs = [0.0f32; NUM_BANDS];
    for (i, cf) in center_freqs.iter_mut().enumerate() {
        let m = mel_min + (mel_max - mel_min) * (i as f32 + 1.0) / (NUM_BANDS as f32 + 1.0);
        *cf = mel_to_hz(m);
    }

    // Goertzel 近似计算各 Mel 中心频带能量（纯 Rust 无外部 FFT 依赖且极快）
    let mut coeffs = [0.0f32; NUM_BANDS];
    for i in 0..NUM_BANDS {
        let k = (0.5 + (FRAME_LEN as f32 * center_freqs[i]) / SAMPLE_RATE).floor();
        let omega = (2.0 * PI * k) / FRAME_LEN as f32;
        coeffs[i] = 2.0 * omega.cos();
    }

    let mut band_sum = [0.0f32; NUM_BANDS];
    let mut band_sq = [0.0f32; NUM_BANDS];
    let mut zcr_sum = 0.0f32;
    let mut centroid_sum = 0.0f32;
    let mut flat_sum = 0.0f32;
    let mut active_frames = 0usize;

    for (fi, &e) in frame_energies.iter().enumerate() {
        if e < vad_thresh {
            continue;
        }
        let start = fi * HOP_LEN;
        let frame = &sig[start..start + FRAME_LEN];

        // 过零率
        let mut zc = 0usize;
        for i in 1..FRAME_LEN {
            if (frame[i] >= 0.0) != (frame[i - 1] >= 0.0) {
                zc += 1;
            }
        }
        zcr_sum += zc as f32 / FRAME_LEN as f32;

        // Mel 频带能量
        let mut weighted_f = 0.0f32;
        let mut total_p = 1e-9f32;
        let mut log_p_sum = 0.0f32;
        for b in 0..NUM_BANDS {
            let mut s1 = 0.0f32;
            let mut s2 = 0.0f32;
            let c = coeffs[b];
            for (n, &x) in frame.iter().enumerate() {
                let win = 0.54 - 0.46 * (2.0 * PI * n as f32 / (FRAME_LEN as f32 - 1.0)).cos();
                let s0 = x * win + c * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let power = (s1 * s1 + s2 * s2 - c * s1 * s2).max(1e-10);
            let log_e = power.ln();
            band_sum[b] += log_e;
            band_sq[b] += log_e * log_e;
            weighted_f += power * center_freqs[b];
            total_p += power;
            log_p_sum += log_e;
        }
        centroid_sum += (weighted_f / total_p) / 4000.0;
        let geom = (log_p_sum / NUM_BANDS as f32).exp();
        let arith = total_p / NUM_BANDS as f32;
        flat_sum += (geom / arith.max(1e-10)).clamp(0.0, 1.0);
        active_frames += 1;
    }

    if active_frames < 8 {
        return None;
    }
    let nf = active_frames as f32;
    let mut emb = Vec::with_capacity(EMBED_DIM);
    // CMVN（去均值）削弱麦克风音量与信道增益影响
    let mut means = [0.0f32; NUM_BANDS];
    let mut grand_mean = 0.0f32;
    for b in 0..NUM_BANDS {
        means[b] = band_sum[b] / nf;
        grand_mean += means[b];
    }
    grand_mean /= NUM_BANDS as f32;

    for b in 0..NUM_BANDS {
        let m = means[b];
        let var = (band_sq[b] / nf - m * m).max(0.0);
        emb.push(m - grand_mean);
        emb.push(var.sqrt());
    }
    emb.push((zcr_sum / nf) * 4.0);
    emb.push((centroid_sum / nf) * 2.0);
    emb.push((flat_sum / nf) * 2.0);
    emb.push((mean_e.sqrt().ln() + 6.0) * 0.15);

    Some(l2_normalize(emb))
}

#[derive(Default)]
pub struct VoiceprintManager {
    /// 无声纹时的在线双质心盲聚类状态
    c1: Option<Vec<f32>>,
    c1_count: usize,
    c2: Option<Vec<f32>>,
    c2_count: usize,
    last_role: String,
}

fn vp_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("voiceprints.json"))
}

pub fn load_profiles() -> Result<Vec<VoiceprintProfile>, String> {
    Ok(read_json_or_default(&vp_path()?))
}

pub fn list_summaries() -> Result<Vec<VoiceprintSummary>, String> {
    Ok(load_profiles()?
        .into_iter()
        .map(|p| VoiceprintSummary {
            id: p.id,
            label: p.label,
            created_at: p.created_at,
        })
        .collect())
}

pub fn enroll_from_pcm(label: &str, pcm_le_bytes: &[u8]) -> Result<VoiceprintSummary, String> {
    let mut pcm = Vec::with_capacity(pcm_le_bytes.len() / 2);
    for &chunk in pcm_le_bytes.as_chunks::<2>().0 {
        pcm.push(i16::from_le_bytes(chunk));
    }
    let emb = extract_embedding(&pcm)
        .ok_or_else(|| "录音有效人声过短或过轻，请贴近麦克风朗读 3~5 秒".to_string())?;

    let mut list = load_profiles()?;
    let profile = VoiceprintProfile {
        id: format!("vp-{}", &Uuid::new_v4().to_string()[..8]),
        label: if label.trim().is_empty() {
            format!("面试官 {}", list.len() + 1)
        } else {
            label.trim().to_string()
        },
        created_at: Local::now().format("%m-%d %H:%M").to_string(),
        embedding: emb,
    };
    let summary = VoiceprintSummary {
        id: profile.id.clone(),
        label: profile.label.clone(),
        created_at: profile.created_at.clone(),
    };
    list.push(profile);
    atomic_write_json(&vp_path()?, &list)?;
    Ok(summary)
}

pub fn clear_profiles() -> Result<(), String> {
    atomic_write_json(&vp_path()?, &Vec::<VoiceprintProfile>::new())
}

pub fn delete_profile(id: &str) -> Result<Vec<VoiceprintSummary>, String> {
    let mut list = load_profiles()?;
    let before = list.len();
    list.retain(|p| p.id != id);
    if list.len() == before {
        return Err("未找到指定声纹记录".to_string());
    }
    atomic_write_json(&vp_path()?, &list)?;
    list_summaries()
}

pub fn rename_profile(id: &str, new_label: &str) -> Result<Vec<VoiceprintSummary>, String> {
    let clean = new_label.trim();
    if clean.is_empty() {
        return Err("面试官姓名不能为空".to_string());
    }
    let mut list = load_profiles()?;
    let Some(target) = list.iter_mut().find(|p| p.id == id) else {
        return Err("未找到指定声纹记录".to_string());
    };
    target.label = clean.to_string();
    atomic_write_json(&vp_path()?, &list)?;
    list_summaries()
}

fn update_centroid(centroid: &mut Vec<f32>, count: usize, sample: &[f32]) {
    let w = 1.0 / (count as f32 + 1.0).min(12.0);
    for (c, &s) in centroid.iter_mut().zip(sample.iter()) {
        *c = *c * (1.0 - w) + s * w;
    }
    *centroid = l2_normalize(centroid.clone());
}

impl VoiceprintManager {
    pub fn reset_session(&mut self) {
        self.c1 = None;
        self.c1_count = 0;
        self.c2 = None;
        self.c2_count = 0;
        self.last_role.clear();
    }

    /// 对单麦切出的单句 PCM 做说话人判定（优先匹配已录入面试官声纹，否则在线双质心盲聚类）
    pub fn classify(&mut self, pcm: &[i16], threshold: f32) -> SpeakerDecision {
        let fallback_role = if self.last_role.is_empty() {
            "candidate".to_string()
        } else {
            self.last_role.clone()
        };

        let Some(emb) = extract_embedding(pcm) else {
            return SpeakerDecision {
                role: fallback_role,
                similarity: 0.0,
                source: "fallback".to_string(),
                speaker_label: None,
            };
        };

        // 1. 若已录入面试官声纹（支持多位面试官），优先直接比对余弦相似度并记录匹配姓名
        if let Ok(profiles) = load_profiles() {
            if !profiles.is_empty() {
                let mut best_sim = 0.0f32;
                let mut best_label: Option<String> = None;
                for p in &profiles {
                    let sim = cosine_sim(&emb, &p.embedding);
                    if sim > best_sim {
                        best_sim = sim;
                        best_label = Some(p.label.clone());
                    }
                }
                let (role, matched_label) = if best_sim >= threshold {
                    ("interviewer".to_string(), best_label)
                } else {
                    ("candidate".to_string(), None)
                };
                self.last_role = role.clone();
                return SpeakerDecision {
                    role,
                    similarity: best_sim.max(0.0),
                    source: "voiceprint".to_string(),
                    speaker_label: matched_label,
                };
            }
        }

        // 2. 未录声纹时：在线双质心盲聚类（c1 = 面试官，c2 = 候选人）
        let split_thresh = (threshold + 0.12).clamp(0.55, 0.88);
        match (&mut self.c1, &mut self.c2) {
            (None, _) => {
                self.c1 = Some(emb);
                self.c1_count = 1;
                self.last_role = "interviewer".to_string();
                SpeakerDecision {
                    role: "interviewer".to_string(),
                    similarity: 1.0,
                    source: "cluster".to_string(),
                    speaker_label: None,
                }
            }
            (Some(c1), None) => {
                let s1 = cosine_sim(&emb, c1);
                if s1 >= split_thresh {
                    update_centroid(c1, self.c1_count, &emb);
                    self.c1_count += 1;
                    self.last_role = "interviewer".to_string();
                    SpeakerDecision {
                        role: "interviewer".to_string(),
                        similarity: s1,
                        source: "cluster".to_string(),
                        speaker_label: None,
                    }
                } else {
                    self.c2 = Some(emb);
                    self.c2_count = 1;
                    self.last_role = "candidate".to_string();
                    SpeakerDecision {
                        role: "candidate".to_string(),
                        similarity: 1.0 - s1,
                        source: "cluster".to_string(),
                        speaker_label: None,
                    }
                }
            }
            (Some(c1), Some(c2)) => {
                let s1 = cosine_sim(&emb, c1);
                let s2 = cosine_sim(&emb, c2);
                if s1 >= s2 {
                    update_centroid(c1, self.c1_count, &emb);
                    self.c1_count += 1;
                    self.last_role = "interviewer".to_string();
                    SpeakerDecision {
                        role: "interviewer".to_string(),
                        similarity: s1,
                        source: "cluster".to_string(),
                        speaker_label: None,
                    }
                } else {
                    update_centroid(c2, self.c2_count, &emb);
                    self.c2_count += 1;
                    self.last_role = "candidate".to_string();
                    SpeakerDecision {
                        role: "candidate".to_string(),
                        similarity: s2,
                        source: "cluster".to_string(),
                        speaker_label: None,
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_tone(freq: f32, secs: f32) -> Vec<i16> {
        let n = (SAMPLE_RATE * secs) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE;
                let v = 0.5 * (2.0 * PI * freq * t).sin() + 0.25 * (2.0 * PI * freq * 2.0 * t).sin();
                (v * 20000.0) as i16
            })
            .collect()
    }

    #[test]
    fn ring_buffer_slices_expected_length() {
        let mut rb = AudioRingBuffer::new(5);
        let pcm = vec![0u8; 16000 * 2 * 2]; // 2 seconds
        rb.append_le_bytes(&pcm);
        let sl = rb.slice_ms(500, 1500, 0);
        assert_eq!(sl.len(), 16000);
    }

    #[test]
    fn embedding_separates_distinct_pitches() {
        let low_a = extract_embedding(&synth_tone(140.0, 1.0)).unwrap();
        let low_b = extract_embedding(&synth_tone(145.0, 1.0)).unwrap();
        let high = extract_embedding(&synth_tone(380.0, 1.0)).unwrap();
        assert!(cosine_sim(&low_a, &low_b) > cosine_sim(&low_a, &high));
    }
}

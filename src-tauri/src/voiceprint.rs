use crate::speaker_embed::{self, EMBED_DIM};
use crate::storage::{app_data_dir, atomic_write_json, read_json};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ops::Range;
use std::path::PathBuf;
use uuid::Uuid;

/// 人声越短分数越低：2 秒以上用完整阈值，越短越放宽，最多放宽这么多
const SHORT_RELIEF: f32 = 0.08;
/// 与判定线的差距小于此值视为拿不准，需要参考本场候选人声音和前后句
const UNSURE_MARGIN: f32 = 0.10;
/// 短于此时长的分句并入相邻分句后再识别
const MIN_CLAUSE_MS: u64 = 900;
/// 没有标点和停顿的长句，超过此时长也要切开检查
const MAX_CLAUSE_MS: u64 = 4000;
/// 字间停顿达到此时长即可作为切分点
const PAUSE_MS: u64 = 250;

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
    /// 旧版算法录入的声纹，无法与新模型比对，需要重新录入
    pub outdated: bool,
}

impl VoiceprintProfile {
    fn is_outdated(&self) -> bool {
        self.embedding.len() != EMBED_DIM
    }

    fn summary(&self) -> VoiceprintSummary {
        VoiceprintSummary {
            id: self.id.clone(),
            label: self.label.clone(),
            created_at: self.created_at.clone(),
            outdated: self.is_outdated(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpeakerDecision {
    pub role: String,               // "interviewer" | "candidate"
    pub similarity: f32,            // 0.0 ~ 1.0
    pub source: String,             // "voiceprint" | "cluster" | "fallback"
    pub speaker_label: Option<String>,
    /// 分数离判定线足够远
    pub confident: bool,
}

/// 带流绝对时间的字/词，text 含其后的标点
#[derive(Debug, Clone, PartialEq)]
pub struct TimedWord {
    pub begin_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// 一句转写按说话人切开后的一段
#[derive(Debug, Clone)]
pub struct SpeakerSegment {
    pub text: String,
    pub decision: SpeakerDecision,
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

#[derive(Default)]
pub struct VoiceprintManager {
    /// 未录声纹时，把本场第一个说话人当作面试官
    interviewer: Option<Centroid>,
    /// 本场候选人的声音，由明确不是面试官的语音积累而成
    candidate: Option<Centroid>,
}

struct Centroid {
    vec: Vec<f32>,
    count: usize,
}

impl Centroid {
    fn add(slot: &mut Option<Self>, sample: &[f32]) {
        match slot {
            None => {
                *slot = Some(Self {
                    vec: sample.to_vec(),
                    count: 1,
                })
            }
            Some(c) => {
                let w = 1.0 / (c.count as f32 + 1.0).min(12.0);
                for (v, &s) in c.vec.iter_mut().zip(sample) {
                    *v = *v * (1.0 - w) + s * w;
                }
                c.vec = l2_normalize(std::mem::take(&mut c.vec));
                c.count += 1;
            }
        }
    }
}

fn vp_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("voiceprints.json"))
}

pub fn load_profiles() -> Result<Vec<VoiceprintProfile>, String> {
    Ok(read_json(&vp_path()?)?.unwrap_or_default())
}

pub fn list_summaries() -> Result<Vec<VoiceprintSummary>, String> {
    Ok(load_profiles()?
        .iter()
        .map(VoiceprintProfile::summary)
        .collect())
}

pub fn enroll_from_pcm(label: &str, pcm_le_bytes: &[u8]) -> Result<VoiceprintSummary, String> {
    let mut pcm = Vec::with_capacity(pcm_le_bytes.len() / 2);
    for &chunk in pcm_le_bytes.as_chunks::<2>().0 {
        pcm.push(i16::from_le_bytes(chunk));
    }
    let emb = speaker_embed::embed(&pcm)?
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
    let summary = profile.summary();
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

fn ends_clause(text: &str) -> bool {
    text.trim_end()
        .ends_with(['。', '？', '！', '，', '；', '?', '!', ',', ';'])
}

/// 把一句话切成适合单独识别声纹的分句，返回 words 的下标区间。
/// 换人说话几乎总伴随标点或停顿，所以只在这些位置切。
fn split_clauses(words: &[TimedWord]) -> Vec<Range<usize>> {
    let span = |r: &Range<usize>| words[r.end - 1].end_ms.saturating_sub(words[r.start].begin_ms);
    let gap = |i: usize| words[i].begin_ms.saturating_sub(words[i - 1].end_ms);

    let mut raw: Vec<Range<usize>> = Vec::new();
    let mut start = 0;
    for i in 1..=words.len() {
        if i == words.len() || ends_clause(&words[i - 1].text) || gap(i) >= PAUSE_MS {
            raw.push(start..i);
            start = i;
        }
    }

    // 过长的分句从中间三分之一里停顿最大的字间切开
    let mut clauses: Vec<Range<usize>> = Vec::new();
    raw.reverse();
    while let Some(r) = raw.pop() {
        let len = r.len();
        if span(&r) > MAX_CLAUSE_MS && len >= 6 {
            let cut = (r.start + len / 3..=r.start + len * 2 / 3)
                .max_by_key(|&i| gap(i))
                .unwrap_or(r.start + len / 2);
            raw.push(cut..r.end);
            raw.push(r.start..cut);
        } else {
            clauses.push(r);
        }
    }

    // 过短的分句并入停顿更小的一侧
    while clauses.len() > 1 {
        let Some(i) = clauses.iter().position(|r| span(r) < MIN_CLAUSE_MS) else {
            break;
        };
        let join_prev = i + 1 == clauses.len()
            || (i > 0 && gap(clauses[i].start) <= gap(clauses[i + 1].start));
        let left = if join_prev { i - 1 } else { i };
        clauses[left].end = clauses[left + 1].end;
        clauses.remove(left + 1);
    }
    clauses
}

#[derive(Clone)]
struct Scored {
    range: Range<usize>,
    dur_ms: u64,
    emb: Vec<f32>,
    /// None = 候选人，Some(i) = 第 i 个面试官声纹
    who: Option<usize>,
    similarity: f32,
    /// 正数偏向面试官，负数偏向候选人
    margin: f32,
}

impl VoiceprintManager {
    pub fn reset_session(&mut self) {
        *self = Self::default();
    }

    fn score(&self, refs: &[&[f32]], threshold: f32, item: &mut Scored) {
        let (idx, best) = refs
            .iter()
            .enumerate()
            .map(|(i, r)| (i, cosine_sim(&item.emb, r)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0, 0.0));
        let relief = SHORT_RELIEF * (1.0 - item.dur_ms as f32 / 2000.0).max(0.0);
        let mut margin = best - (threshold - relief);
        // 拿不准时，看它更像面试官还是更像本场候选人
        if margin.abs() < UNSURE_MARGIN {
            if let Some(c) = &self.candidate {
                margin = best - cosine_sim(&item.emb, &c.vec);
            }
        }
        item.similarity = best.max(0.0);
        item.margin = margin;
        item.who = (margin >= 0.0).then_some(idx);
    }

    /// 合并相邻的同一说话人，并用合并后的声纹重新打分
    fn merge(&self, refs: &[&[f32]], threshold: f32, items: Vec<Scored>) -> Vec<Scored> {
        let mut out: Vec<Scored> = Vec::new();
        for it in items {
            match out.last_mut() {
                Some(prev) if prev.who == it.who => {
                    let (a, b) = (prev.dur_ms as f32, it.dur_ms as f32);
                    let sum = prev.emb.iter().zip(&it.emb).map(|(x, y)| x * a + y * b);
                    prev.emb = l2_normalize(sum.collect());
                    prev.dur_ms += it.dur_ms;
                    prev.range.end = it.range.end;
                    self.score(refs, threshold, prev);
                }
                _ => out.push(it),
            }
        }
        out
    }

    /// 把一句转写按说话人切段。已录声纹时，匹配上的是面试官，匹配不上的一律是候选人；
    /// 未录声纹时，以本场第一个说话人为面试官做区分。
    /// `slice(begin_ms, end_ms)` 返回对应时间段的 PCM。
    pub fn identify(
        &mut self,
        words: &[TimedWord],
        profiles: &[VoiceprintProfile],
        threshold: f32,
        slice: impl Fn(u64, u64) -> Vec<i16>,
        embed: impl Fn(&[i16]) -> Option<Vec<f32>>,
    ) -> Vec<SpeakerSegment> {
        if words.is_empty() {
            return Vec::new();
        }
        let join = |r: &Range<usize>| -> String {
            words[r.clone()].iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string()
        };
        let profiles: Vec<&VoiceprintProfile> = profiles.iter().filter(|p| !p.is_outdated()).collect();
        let enrolled = !profiles.is_empty();

        // 人声不足以识别的分句先并入前一段（开头的并入后一段）
        let mut items: Vec<Scored> = Vec::new();
        let mut head = 0;
        for range in split_clauses(words) {
            let (b, e) = (words[range.start].begin_ms, words[range.end - 1].end_ms);
            match (embed(&slice(b, e)), items.last_mut()) {
                (Some(emb), _) => items.push(Scored {
                    range: std::mem::replace(&mut head, range.end)..range.end,
                    dur_ms: e.saturating_sub(b).max(1),
                    emb,
                    who: None,
                    similarity: 0.0,
                    margin: 0.0,
                }),
                (None, Some(prev)) => {
                    prev.range.end = range.end;
                    head = range.end;
                }
                (None, None) => {}
            }
        }
        if items.is_empty() {
            return vec![SpeakerSegment {
                text: join(&(0..words.len())),
                decision: SpeakerDecision {
                    role: "candidate".to_string(),
                    similarity: 0.0,
                    source: "fallback".to_string(),
                    speaker_label: None,
                    confident: false,
                },
            }];
        }

        let first_voice = !enrolled && self.interviewer.is_none();
        if first_voice {
            Centroid::add(&mut self.interviewer, &items[0].emb);
        }
        let session_ref = self.interviewer.as_ref().map(|c| c.vec.clone());
        let refs: Vec<&[f32]> = if enrolled {
            profiles.iter().map(|p| p.embedding.as_slice()).collect()
        } else {
            session_ref.iter().map(Vec::as_slice).collect()
        };

        for it in &mut items {
            self.score(&refs, threshold, it);
        }
        // 拿不准的分句，如果前后是同一个人，就跟随前后
        for i in 1..items.len().saturating_sub(1) {
            let around = items[i - 1].who;
            if around == items[i + 1].who && items[i].margin.abs() < UNSURE_MARGIN {
                items[i].who = around;
            }
        }
        // 合并后重新打分可能改判，直到稳定
        loop {
            let before = items.len();
            items = self.merge(&refs, threshold, items);
            if items.len() == before {
                break;
            }
        }

        for it in &items {
            if it.margin <= -UNSURE_MARGIN && it.dur_ms >= 1500 {
                Centroid::add(&mut self.candidate, &it.emb);
            } else if !enrolled && !first_voice && it.margin >= UNSURE_MARGIN {
                Centroid::add(&mut self.interviewer, &it.emb);
            }
        }

        items
            .iter()
            .map(|it| SpeakerSegment {
                text: join(&it.range),
                decision: SpeakerDecision {
                    role: if it.who.is_some() { "interviewer" } else { "candidate" }.to_string(),
                    similarity: it.similarity,
                    source: if enrolled { "voiceprint" } else { "cluster" }.to_string(),
                    speaker_label: it.who.filter(|_| enrolled).map(|i| profiles[i].label.clone()),
                    confident: it.margin.abs() >= UNSURE_MARGIN && !first_voice,
                },
            })
            .filter(|s| !s.text.is_empty())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: usize = 0; // 已录面试官
    const B: usize = 1; // 候选人
    const C: usize = 2; // 第二位面试官

    fn voice(who: usize) -> Vec<f32> {
        let mut v = vec![0.0; EMBED_DIM];
        v[who] = 1.0;
        v
    }

    fn profile(label: &str, embedding: Vec<f32>) -> VoiceprintProfile {
        VoiceprintProfile {
            id: label.to_string(),
            label: label.to_string(),
            created_at: String::new(),
            embedding,
        }
    }

    /// 每字 200ms 连续排列；`turns` 为（说话人, 文本）
    fn script(turns: &[(usize, &str)]) -> (Vec<TimedWord>, Vec<(u64, usize)>) {
        let mut words: Vec<TimedWord> = Vec::new();
        let mut ends = Vec::new();
        let mut t = 0;
        for (who, text) in turns {
            for ch in text.chars() {
                if ends_clause(&ch.to_string()) {
                    words.last_mut().unwrap().text.push(ch);
                } else {
                    words.push(TimedWord { begin_ms: t, end_ms: t + 200, text: ch.to_string() });
                    t += 200;
                }
            }
            ends.push((t, *who));
        }
        (words, ends)
    }

    /// 用“中点时刻是谁在说话”代替真实音频和模型
    fn run(vp: &mut VoiceprintManager, turns: &[(usize, &str)], profiles: &[VoiceprintProfile]) -> Vec<(String, String)> {
        let (words, ends) = script(turns);
        vp.identify(
            &words,
            profiles,
            0.40,
            |b, e| vec![((b + e) / 2 / 10) as i16],
            |pcm| {
                let mid = pcm[0] as u64 * 10;
                ends.iter().find(|(end, _)| mid < *end).map(|(_, who)| voice(*who))
            },
        )
        .into_iter()
        .map(|s| (s.decision.speaker_label.unwrap_or(s.decision.role), s.text))
        .collect()
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.to_string(), b.to_string())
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
    fn question_and_answer_in_one_sentence_are_split() {
        let got = run(
            &mut VoiceprintManager::default(),
            &[(A, "请介绍一下你的项目，主要负责什么？"), (B, "我之前负责支付系统，带三个人。")],
            &[profile("王总", voice(A))],
        );
        assert_eq!(
            got,
            [pair("王总", "请介绍一下你的项目，主要负责什么？"), pair("candidate", "我之前负责支付系统，带三个人。")]
        );
    }

    #[test]
    fn unmatched_voice_is_candidate_and_interviewers_are_told_apart() {
        let profiles = [profile("王总", voice(A)), profile("李工", voice(C))];
        let mut vp = VoiceprintManager::default();
        assert_eq!(run(&mut vp, &[(B, "我毕业以后一直做后端开发。")], &profiles), [pair("candidate", "我毕业以后一直做后端开发。")]);
        assert_eq!(run(&mut vp, &[(C, "数据库分库是怎么做的？")], &profiles), [pair("李工", "数据库分库是怎么做的？")]);
    }

    #[test]
    fn unsure_voice_is_compared_with_known_candidate() {
        let profiles = [profile("王总", voice(A))];
        let mut vp = VoiceprintManager::default();
        run(&mut vp, &[(B, "我毕业以后一直做后端开发。")], &profiles);
        let words = script(&[(B, "这个方案后来上线了效果不错。")]).0;
        // 与面试官 0.45（过线），但与候选人 0.8，应判为候选人
        let mut mixed = vec![0.0; EMBED_DIM];
        (mixed[A], mixed[B], mixed[5]) = (0.45, 0.8, 0.3969);
        let got = vp.identify(&words, &profiles, 0.40, |_, _| vec![], |_| Some(mixed.clone()));
        assert_eq!(got[0].decision.role, "candidate");
    }

    #[test]
    fn outdated_profiles_fall_back_to_first_speaker() {
        let old = [profile("王总", vec![0.1; 52])];
        assert!(old[0].summary().outdated);
        let mut vp = VoiceprintManager::default();
        assert_eq!(run(&mut vp, &[(A, "你好请先做个自我介绍吧。")], &old)[0].0, "interviewer");
        assert_eq!(run(&mut vp, &[(B, "好的我叫小明做了五年开发。")], &old)[0].0, "candidate");
        assert_eq!(run(&mut vp, &[(A, "为什么考虑换工作呢你说说？")], &old)[0].0, "interviewer");
    }

    #[test]
    fn too_short_to_identify_is_candidate_and_keeps_text() {
        let (words, _) = script(&[(B, "嗯。")]);
        let got = VoiceprintManager::default().identify(&words, &[profile("王总", voice(A))], 0.40, |_, _| vec![], |_| None);
        assert_eq!((got[0].text.as_str(), got[0].decision.source.as_str()), ("嗯。", "fallback"));
        assert_eq!(got[0].decision.role, "candidate");
    }

    #[test]
    fn clauses_cover_all_words_and_long_runs_are_cut() {
        let (words, _) = script(&[(A, "这是一段完全没有任何标点符号而且说得非常非常长的一句话中间也没有停顿"), (B, "好。")]);
        let clauses = split_clauses(&words);
        assert!(clauses.len() >= 2);
        assert_eq!(clauses[0].start, 0);
        assert_eq!(clauses.last().unwrap().end, words.len());
        assert!(clauses.windows(2).all(|w| w[0].end == w[1].start));
    }
}

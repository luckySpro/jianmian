//! 说话人声纹向量：80 维 Kaldi fbank + 3D-Speaker CAM++（中文 16k）模型，用纯 Rust 的 tract 推理。
use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::f32::consts::PI;
use std::sync::{Arc, OnceLock};
use tract_onnx::prelude::*;

/// 声纹向量维度，也用来识别旧版（52 维）声纹记录
pub const EMBED_DIM: usize = 192;

const MODEL_BYTES: &[u8] = include_bytes!("../assets/campplus_zh_16k.onnx");
const FRAME_LEN: usize = 400; // 25ms @ 16kHz
const HOP_LEN: usize = 160; // 10ms @ 16kHz
const FFT_LEN: usize = 512;
const NUM_MEL: usize = 80;
/// 有效人声少于 0.4 秒时向量不可靠，不输出
const MIN_VOICED_FRAMES: usize = 40;
/// 单次推理最长 6 秒，再长不会更准，只会更慢
const MAX_FRAMES: usize = 600;

type Plan = Arc<TypedRunnableModel>;

struct Frontend {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    /// 每个 Mel 频带的（起始 FFT 下标，权重）
    mel: Vec<(usize, Vec<f32>)>,
}

fn hz_to_mel(hz: f32) -> f32 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

impl Frontend {
    fn new() -> Self {
        let window = (0..FRAME_LEN)
            .map(|n| (0.5 - 0.5 * (2.0 * PI * n as f32 / (FRAME_LEN as f32 - 1.0)).cos()).powf(0.85))
            .collect();
        let lo = hz_to_mel(20.0);
        let step = (hz_to_mel(8000.0) - lo) / (NUM_MEL as f32 + 1.0);
        let mel = (0..NUM_MEL)
            .map(|b| {
                let left = lo + b as f32 * step;
                let mut start = 0;
                let mut weights = Vec::new();
                for k in 0..FFT_LEN / 2 {
                    let m = hz_to_mel(k as f32 * 16000.0 / FFT_LEN as f32);
                    let w = ((m - left) / step).min((left + 2.0 * step - m) / step);
                    if w > 0.0 {
                        if weights.is_empty() {
                            start = k;
                        }
                        weights.push(w);
                    }
                }
                (start, weights)
            })
            .collect();
        Self {
            fft: FftPlanner::new().plan_fft_forward(FFT_LEN),
            window,
            mel,
        }
    }

    fn frame(&self, frame: &[i16]) -> [f32; NUM_MEL] {
        let mut x: Vec<f32> = frame.iter().map(|&s| s as f32 / 32768.0).collect();
        let mean = x.iter().sum::<f32>() / FRAME_LEN as f32;
        x.iter_mut().for_each(|v| *v -= mean);
        for i in (1..FRAME_LEN).rev() {
            x[i] -= 0.97 * x[i - 1];
        }
        x[0] -= 0.97 * x[0];
        let mut buf = vec![Complex::new(0.0f32, 0.0); FFT_LEN];
        for (c, (v, w)) in buf.iter_mut().zip(x.iter().zip(&self.window)) {
            c.re = v * w;
        }
        self.fft.process(&mut buf);
        let mut out = [0.0f32; NUM_MEL];
        for (o, (start, weights)) in out.iter_mut().zip(&self.mel) {
            let e: f32 = weights
                .iter()
                .zip(&buf[*start..])
                .map(|(w, c)| w * c.norm_sqr())
                .sum();
            *o = e.max(f32::EPSILON).ln();
        }
        out
    }
}

fn frontend() -> &'static Frontend {
    static FRONTEND: OnceLock<Frontend> = OnceLock::new();
    FRONTEND.get_or_init(Frontend::new)
}

fn plan() -> Result<&'static Plan, String> {
    static PLAN: OnceLock<Result<Plan, String>> = OnceLock::new();
    PLAN.get_or_init(|| {
        let build = || -> TractResult<Plan> {
            let mut model = tract_onnx::onnx().model_for_read(&mut &MODEL_BYTES[..])?;
            let frames = model.symbols.sym("T");
            model.set_input_fact(
                0,
                f32::fact(&[1.to_dim(), frames.to_dim(), NUM_MEL.to_dim()]).into(),
            )?;
            model.into_optimized()?.into_runnable()
        };
        build().map_err(|e| format!("加载声纹模型失败: {e:#}"))
    })
    .as_ref()
    .map_err(|e| e.clone())
}

/// 提前加载模型（约 1 秒），避免第一句话才加载
pub fn warm_up() -> Result<(), String> {
    plan().map(|_| ())
}

/// 提取单位长度的声纹向量。去掉静音后有效人声不足 0.4 秒时返回 None。
pub fn embed(pcm: &[i16]) -> Result<Option<Vec<f32>>, String> {
    if pcm.len() < FRAME_LEN {
        return Ok(None);
    }
    let starts: Vec<usize> = (0..=(pcm.len() - FRAME_LEN) / HOP_LEN).map(|i| i * HOP_LEN).collect();
    let energy: Vec<f32> = starts
        .iter()
        .map(|&s| {
            let f = &pcm[s..s + FRAME_LEN];
            let mean = f.iter().map(|&v| v as f32).sum::<f32>() / FRAME_LEN as f32;
            f.iter().map(|&v| (v as f32 - mean).powi(2)).sum::<f32>() / FRAME_LEN as f32
        })
        .collect();
    // 相对最响帧低 35dB 以内、且高于约 -52dBFS 的才算人声；只有底噪的片段不能拿去比对或录入
    let peak = energy.iter().copied().fold(0.0f32, f32::max);
    let floor = (peak * 3.2e-4).max(6700.0);
    let voiced: Vec<usize> = starts
        .iter()
        .zip(&energy)
        .filter(|(_, &e)| e >= floor)
        .map(|(&s, _)| s)
        .take(MAX_FRAMES)
        .collect();
    if voiced.len() < MIN_VOICED_FRAMES {
        return Ok(None);
    }

    let fe = frontend();
    let mut feats = Vec::with_capacity(voiced.len() * NUM_MEL);
    for &s in &voiced {
        feats.extend_from_slice(&fe.frame(&pcm[s..s + FRAME_LEN]));
    }
    let plan = plan()?;
    let run = || -> TractResult<Vec<f32>> {
        let input = Tensor::from_shape(&[1, voiced.len(), NUM_MEL], &feats)?;
        let out = plan.run(tvec!(input.into()))?;
        Ok(out[0].to_plain_array_view::<f32>()?.iter().copied().collect())
    };
    let v = run().map_err(|e| format!("声纹模型推理失败: {e:#}"))?;
    Ok((v.len() == EMBED_DIM && v.iter().all(|x| x.is_finite())).then_some(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buzz(freq: f32, amp: f32) -> Vec<i16> {
        (0..16000 * 2)
            .map(|i| {
                let t = i as f32 / 16000.0;
                let v: f32 = (1..12).map(|h| (2.0 * PI * freq * h as f32 * t).sin() / h as f32).sum();
                (v * amp) as i16
            })
            .collect()
    }

    #[test]
    fn bundled_model_runs_and_returns_unit_vector() {
        let v = embed(&buzz(140.0, 8000.0)).unwrap().unwrap();
        assert_eq!(v.len(), EMBED_DIM);
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-3);
    }

    #[test]
    fn background_noise_and_short_clips_give_no_embedding() {
        assert!(embed(&buzz(140.0, 20.0)).unwrap().is_none());
        assert!(embed(&buzz(140.0, 8000.0)[..16000 * 3 / 10]).unwrap().is_none());
    }
}

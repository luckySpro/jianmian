use crate::storage::{app_data_dir, atomic_write_json, read_json_or_default};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// 主分析引擎："agy" | "claude" | "codex" | "gemini" | "ollama" | "openai_compatible"
    pub analyzer_backend: String,
    pub custom_cli_path: String,
    /// 模型配置
    pub text_model: String,
    pub audio_model: String,
    pub parse_model: String,
    /// OpenAI 兼容接口兜底（如 vLLM / DeepSeek / OpenRouter）
    pub openai_base_url: String,
    pub openai_api_key: String,
    pub openai_model: String,
    /// 阿里云百炼实时流式 ASR
    pub dashscope_api_key: String,
    pub dashscope_asr_model: String,
    /// 声纹与双通道调度参数
    pub vp_threshold: f32,
    pub auto_analyze_interval_sec: u32,
    pub audio_chunk_sec: u32,
    pub audio_analysis_enabled: bool,
    /// 界面偏好
    pub theme: String, // "dark" | "light"
    pub locale: String, // "zh-CN" | "zh-TW" | "en" | "ja"
    /// 音频输入设备路由（空字符串表示默认系统设备）
    #[serde(default)]
    pub mic_device_id: String,
    /// 双轨候选人通道设备（"display" 表示共享标签页/窗口音频，其余为具体 audioinput deviceId 如 BlackHole / iPhone 麦）
    #[serde(default = "default_secondary_device")]
    pub secondary_device_id: String,
}

fn default_secondary_device() -> String {
    "display".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            analyzer_backend: "agy".to_string(),
            custom_cli_path: String::new(),
            text_model: "gemini-4-hydrogen-medium".to_string(),
            audio_model: "gemini-4-carbon-medium".to_string(),
            parse_model: "gemini-4-hydrogen-medium".to_string(),
            openai_base_url: "https://api.openai.com/v1".to_string(),
            openai_api_key: String::new(),
            openai_model: "gpt-4o-mini".to_string(),
            dashscope_api_key: String::new(),
            dashscope_asr_model: "paraformer-realtime-v2".to_string(),
            vp_threshold: 0.72,
            auto_analyze_interval_sec: 15,
            audio_chunk_sec: 90,
            audio_analysis_enabled: true,
            theme: "dark".to_string(),
            locale: "zh-CN".to_string(),
            mic_device_id: String::new(),
            secondary_device_id: "display".to_string(),
        }
    }
}

fn config_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("config.json"))
}

pub fn load_config() -> Result<AppConfig, String> {
    let path = config_path()?;
    Ok(read_json_or_default(&path))
}

pub fn save_config(mut cfg: AppConfig) -> Result<AppConfig, String> {
    if cfg.text_model.trim().is_empty() {
        return Err("Track A 文字分析模型不能为空".to_string());
    }
    if !(0.20..=0.95).contains(&cfg.vp_threshold) {
        return Err("声纹阈值需在 0.20 ~ 0.95 之间".to_string());
    }
    cfg.auto_analyze_interval_sec = cfg.auto_analyze_interval_sec.clamp(8, 120);
    cfg.audio_chunk_sec = cfg.audio_chunk_sec.clamp(30, 300);
    let path = config_path()?;
    atomic_write_json(&path, &cfg)?;
    Ok(cfg)
}

pub fn reset_config() -> Result<AppConfig, String> {
    let cfg = AppConfig::default();
    let path = config_path()?;
    atomic_write_json(&path, &cfg)?;
    Ok(cfg)
}

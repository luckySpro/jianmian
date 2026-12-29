use crate::storage::{app_data_dir, atomic_write_json, push_notice, quarantine, read_json};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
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
    /// 主引擎不可用时用千问兜底（复用上面的百炼 Key）
    #[serde(default = "default_true")]
    pub qwen_fallback_enabled: bool,
    #[serde(default = "default_qwen_text_model")]
    pub qwen_text_model: String,
    #[serde(default = "default_qwen_audio_model")]
    pub qwen_audio_model: String,
    /// 声纹与双通道调度参数
    /// 面试官声纹判定线。换用 CAM++ 模型后分数尺度变了，旧字段 vp_threshold 不再读取
    pub speaker_threshold: f32,
    pub auto_analyze_interval_sec: u32,
    pub audio_chunk_sec: u32,
    pub audio_analysis_enabled: bool,
    /// 界面偏好
    pub theme: String, // "dark" | "light"
    pub locale: String, // "zh-CN" | "zh-TW" | "en" | "ja"
    /// 音频输入设备路由（空字符串表示默认系统设备）
    #[serde(default)]
    pub mic_device_id: String,
    /// 双轨候选人通道设备（"display" 表示自动：macOS 直接采集系统声音，其他系统共享标签页/窗口音频；其余为具体 audioinput deviceId 如 BlackHole / iPhone 麦）
    #[serde(default = "default_secondary_device")]
    pub secondary_device_id: String,
    /// 出题策略配置（全部可在「全局设置 → 出题策略与提示词」可视化管理）
    #[serde(default = "default_true")]
    pub q_avoid_repeat: bool,
    #[serde(default = "default_true")]
    pub q_dual_track_mode: bool,
    #[serde(default = "default_true")]
    pub q_include_watch_for: bool,
    #[serde(default = "default_true")]
    pub q_auto_fill_blindspots: bool,
    #[serde(default = "default_true")]
    pub q_lock_active_on_refresh: bool,
    #[serde(default = "default_interview_minutes")]
    pub q_target_duration_min: u32,
    #[serde(default)]
    pub q_custom_rules: String,
    /// 鉴见能力平台（jj-core）集成配置项（全部在界面内维护，默认关闭保持离线可用）
    #[serde(default)]
    pub jj_enabled: bool,
    #[serde(default = "default_jj_base_url")]
    pub jj_base_url: String,
    #[serde(default)]
    pub jj_api_key: String,
    #[serde(default = "default_jj_subject")]
    pub jj_subject: String,
}

fn default_jj_base_url() -> String {
    "http://127.0.0.1:9010".to_string()
}

fn default_jj_subject() -> String {
    "user:interviewer".to_string()
}

fn default_qwen_text_model() -> String {
    "qwen3.7-plus".to_string()
}

fn default_qwen_audio_model() -> String {
    "qwen3.8-omni-flash".to_string()
}

fn default_true() -> bool {
    true
}

fn default_interview_minutes() -> u32 {
    30
}

impl AppConfig {
    pub fn uses_auto_candidate_channel(&self) -> bool {
        matches!(self.secondary_device_id.as_str(), "" | "display")
    }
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
            speaker_threshold: 0.40,
            qwen_fallback_enabled: true,
            qwen_text_model: default_qwen_text_model(),
            qwen_audio_model: default_qwen_audio_model(),
            auto_analyze_interval_sec: 15,
            audio_chunk_sec: 90,
            audio_analysis_enabled: true,
            theme: "dark".to_string(),
            locale: "zh-CN".to_string(),
            mic_device_id: String::new(),
            secondary_device_id: "display".to_string(),
            q_avoid_repeat: true,
            q_dual_track_mode: true,
            q_include_watch_for: true,
            q_auto_fill_blindspots: true,
            q_lock_active_on_refresh: true,
            q_target_duration_min: 30,
            q_custom_rules: String::new(),
            jj_enabled: false,
            jj_base_url: "http://127.0.0.1:9010".to_string(),
            jj_api_key: String::new(),
            jj_subject: "user:interviewer".to_string(),
        }
    }
}

fn config_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("config.json"))
}

pub fn load_config() -> Result<AppConfig, String> {
    let path = config_path()?;
    match read_json(&path) {
        Ok(cfg) => Ok(cfg.unwrap_or_default()),
        Err(_) => {
            let kept = quarantine(&path)?;
            push_notice(format!(
                "设置文件损坏且没有可用备份，已恢复默认设置，API Key 需要重新填写；原文件保留在 {}",
                kept.display()
            ));
            Ok(AppConfig::default())
        }
    }
}

pub fn save_config(mut cfg: AppConfig) -> Result<AppConfig, String> {
    if cfg.text_model.trim().is_empty() {
        return Err("Track A 文字分析模型不能为空".to_string());
    }
    if !(0.20..=0.70).contains(&cfg.speaker_threshold) {
        return Err("声纹阈值需在 0.20 ~ 0.70 之间".to_string());
    }
    cfg.auto_analyze_interval_sec = cfg.auto_analyze_interval_sec.clamp(8, 120);
    cfg.audio_chunk_sec = cfg.audio_chunk_sec.clamp(30, 300);
    cfg.q_target_duration_min = cfg.q_target_duration_min.clamp(10, 180);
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

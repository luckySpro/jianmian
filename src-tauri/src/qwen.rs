//! 千问兜底：主引擎不可用时，复用语音转写的百炼 API Key 调用千问完成文字分析与原声复核
use crate::config::AppConfig;
use base64::Engine as _;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

const CHAT_URL: &str = "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions";
/// 百炼限制 Base64 编码后的音频小于 10MB
const MAX_AUDIO_BASE64_LEN: usize = 10 * 1000 * 1000;

/// 已开启兜底且填写了百炼 Key
pub fn is_ready(cfg: &AppConfig) -> bool {
    cfg.qwen_fallback_enabled && !cfg.dashscope_api_key.trim().is_empty()
}

fn text_payload(model: &str, system_prompt: &str, user_prompt: &str) -> Value {
    json!({
        "model": model,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_prompt }
        ],
        "temperature": 0.2,
        // 关闭思考以保证兜底时的响应速度
        "enable_thinking": false
    })
}

fn audio_payload(model: &str, prompt: &str, audio_base64: &str, format: &str) -> Value {
    json!({
        "model": model,
        "messages": [{
            "role": "user",
            "content": [
                {
                    "type": "input_audio",
                    "input_audio": { "data": format!("data:;base64,{audio_base64}"), "format": format }
                },
                { "type": "text", "text": prompt }
            ]
        }],
        "modalities": ["text"],
        // Qwen-Omni 系列要求流式输出
        "stream": true,
        "enable_thinking": false
    })
}

async fn post(cfg: &AppConfig, payload: &Value, timeout_sec: u64) -> Result<String, String> {
    let resp = reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_sec))
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))?
        .post(CHAT_URL)
        .bearer_auth(cfg.dashscope_api_key.trim())
        .json(payload)
        .send()
        .await
        .map_err(|e| format!("请求千问失败: {e}"))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("读取千问响应失败: {e}"))?;
    if !status.is_success() {
        let short: String = body.chars().take(300).collect();
        return Err(format!("千问返回 HTTP {status}：{short}"));
    }
    Ok(body)
}

fn parse_reply(body: &str) -> Result<String, String> {
    let val: Value =
        serde_json::from_str(body).map_err(|e| format!("解析千问响应失败: {e}"))?;
    val["choices"][0]["message"]["content"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .ok_or_else(|| "千问没有返回内容".to_string())
}

/// 拼接流式响应中的文字；流中途报错或没有正常结束时返回错误，避免把半截结果当成完整结果
fn parse_stream(body: &str) -> Result<String, String> {
    let mut text = String::new();
    let mut finished = false;
    for data in body.lines().filter_map(|l| l.strip_prefix("data:")) {
        let data = data.trim();
        if data == "[DONE]" {
            finished = true;
            break;
        }
        let val: Value =
            serde_json::from_str(data).map_err(|e| format!("解析千问响应失败: {e}"))?;
        if let Some(msg) = val["error"]["message"].as_str() {
            return Err(format!("千问返回错误：{msg}"));
        }
        let choice = &val["choices"][0];
        if let Some(part) = choice["delta"]["content"].as_str() {
            text.push_str(part);
        }
        if choice["finish_reason"].as_str() == Some("length") {
            return Err("千问输出过长被截断，请调小原声切片间隔后重试".to_string());
        }
    }
    if !finished {
        return Err("千问响应中途断开".to_string());
    }
    if text.trim().is_empty() {
        return Err("千问没有返回内容".to_string());
    }
    Ok(text)
}

pub async fn chat(
    cfg: &AppConfig,
    system_prompt: &str,
    user_prompt: &str,
    timeout_sec: u64,
) -> Result<String, String> {
    let payload = text_payload(cfg.qwen_text_model.trim(), system_prompt, user_prompt);
    parse_reply(&post(cfg, &payload, timeout_sec).await?)
}

/// 直接把录音内容发给千问（千问不能像 agy 那样读取本机文件）
pub async fn listen(
    cfg: &AppConfig,
    prompt: &str,
    audio: &Path,
    timeout_sec: u64,
) -> Result<String, String> {
    let bytes = std::fs::read(audio).map_err(|e| format!("读取录音切片失败: {e}"))?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    if encoded.len() >= MAX_AUDIO_BASE64_LEN {
        return Err("录音切片超过千问 10MB 上限，请安装 ffmpeg 或调小原声切片间隔".to_string());
    }
    let format = audio
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("mp3")
        .to_lowercase();
    let payload = audio_payload(cfg.qwen_audio_model.trim(), prompt, &encoded, &format);
    parse_stream(&post(cfg, &payload, timeout_sec).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_needs_switch_and_key() {
        let mut cfg = AppConfig::default();
        assert!(!is_ready(&cfg));
        cfg.dashscope_api_key = "sk-x".to_string();
        assert!(is_ready(&cfg));
        cfg.qwen_fallback_enabled = false;
        assert!(!is_ready(&cfg));
    }

    #[test]
    fn stream_joins_parts() {
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"{\\\"a\\\"\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\":1}\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{}}\n\ndata: [DONE]\n";
        assert_eq!(parse_stream(body).unwrap(), "{\"a\":1}");
    }

    #[test]
    fn stream_rejects_partial_output() {
        let cut = "data: {\"choices\":[{\"delta\":{\"content\":\"half\"}}]}\n";
        assert!(parse_stream(cut).is_err());
        let too_long = "data: {\"choices\":[{\"delta\":{\"content\":\"x\"},\"finish_reason\":\"length\"}]}\ndata: [DONE]\n";
        assert!(parse_stream(too_long).unwrap_err().contains("截断"));
    }

    #[test]
    fn audio_payload_embeds_recording() {
        let p = audio_payload("m", "听", "QUJD", "mp3");
        let audio = &p["messages"][0]["content"][0]["input_audio"];
        assert_eq!(audio["data"], "data:;base64,QUJD");
        assert_eq!(audio["format"], "mp3");
        assert_eq!(p["stream"], true);
    }
}

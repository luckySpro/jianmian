//! 设置页「模型」下拉列表的数据来源：优先向所选引擎实时查询，查询失败时退回内置列表
use crate::config::AppConfig;
use crate::engine::{resolve_bin, run_command_with_timeout};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

const LIST_TIMEOUT_SEC: u64 = 20;

#[derive(Debug, Clone, Serialize)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelList {
    pub models: Vec<ModelOption>,
    /// 切换到该引擎时默认选中的模型（列表为空时为空字符串）
    pub recommended: String,
    /// 需要告诉用户的情况，例如实时查询失败
    pub note: String,
}

fn opt(id: &str, label: &str) -> ModelOption {
    ModelOption {
        id: id.to_string(),
        label: label.to_string(),
    }
}

fn build_list(models: Vec<ModelOption>, preferred: &str, note: String) -> ModelList {
    let recommended = models
        .iter()
        .find(|m| m.id == preferred)
        .or_else(|| models.first())
        .map(|m| m.id.clone())
        .unwrap_or_default();
    ModelList {
        models,
        recommended,
        note,
    }
}

/// `agy models` 每行一个模型标识；跳过标题、提示等不像标识的行
fn parse_agy_models(raw: &str) -> Vec<ModelOption> {
    let mut out: Vec<ModelOption> = Vec::new();
    for line in raw.lines() {
        let id = line
            .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '*' | '-' | '•' | '>'))
            .split_whitespace()
            .next()
            .unwrap_or("");
        // 部分模型名不带版本号，例如 gemini-helium-medium
        let looks_like_id = id.contains('-')
            && (id.starts_with("gemini-") || id.chars().any(|c| c.is_ascii_digit()))
            && id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-._".contains(c));
        if looks_like_id && !out.iter().any(|m| m.id == id) {
            out.push(opt(id, id));
        }
    }
    out
}

/// `codex debug models` 输出 JSON 目录，只保留选择器中可见的模型
fn parse_codex_models(raw: &str) -> Vec<ModelOption> {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    val["models"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter(|m| m["visibility"].as_str() != Some("hide"))
                .filter_map(|m| m["slug"].as_str())
                .map(|slug| opt(slug, slug))
                .collect()
        })
        .unwrap_or_default()
}

/// `ollama list` 首行为表头，首列为模型名
fn parse_ollama_models(raw: &str) -> Vec<ModelOption> {
    raw.lines()
        .filter_map(|l| l.split_whitespace().next())
        .filter(|name| *name != "NAME" && name.contains(':'))
        .map(|name| opt(name, name))
        .collect()
}

/// OpenAI 兼容 `/models` 响应，排除明显不能用于对话的模型
fn parse_openai_models(val: &Value) -> Vec<ModelOption> {
    const NOT_CHAT: [&str; 8] = [
        "embedding",
        "whisper",
        "tts",
        "dall-e",
        "moderation",
        "transcribe",
        "realtime",
        "gpt-image",
    ];
    let mut ids: Vec<&str> = val["data"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|m| m["id"].as_str()).collect())
        .unwrap_or_default();
    ids.retain(|id| !NOT_CHAT.iter().any(|k| id.to_lowercase().contains(k)));
    ids.sort_unstable();
    ids.dedup();
    ids.into_iter().map(|id| opt(id, id)).collect()
}

async fn query_cli(cfg: &AppConfig, name: &str, args: &[&str]) -> Result<String, String> {
    let bin = resolve_bin(cfg, name)?;
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    run_command_with_timeout(&bin, &args, LIST_TIMEOUT_SEC).await
}

async fn query_openai_models(cfg: &AppConfig) -> Result<Vec<ModelOption>, String> {
    let key = cfg.openai_api_key.trim();
    if key.is_empty() {
        return Err("填写 API Key 后可获取模型列表".to_string());
    }
    let url = format!("{}/models", cfg.openai_base_url.trim().trim_end_matches('/'));
    let resp = reqwest::Client::builder()
        .timeout(Duration::from_secs(LIST_TIMEOUT_SEC))
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))?
        .get(&url)
        .bearer_auth(key)
        .send()
        .await
        .map_err(|e| format!("请求 {url} 失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("获取模型列表失败：{url} 返回 HTTP {}", resp.status()));
    }
    let val: Value = resp
        .json()
        .await
        .map_err(|e| format!("解析模型列表失败: {e}"))?;
    Ok(parse_openai_models(&val))
}

/// 实时查询结果为空或出错时使用内置列表，并说明原因
fn live_or_builtin(
    live: Result<Vec<ModelOption>, String>,
    builtin: &[&str],
    preferred: &str,
) -> ModelList {
    let reason = match live {
        Ok(models) if !models.is_empty() => return build_list(models, preferred, String::new()),
        Ok(_) => "未识别到模型".to_string(),
        Err(e) => e,
    };
    build_list(
        builtin.iter().map(|id| opt(id, id)).collect(),
        preferred,
        format!("无法实时读取模型列表，当前为内置列表，可能与账号可用模型不一致（{reason}）"),
    )
}

/// 列出 `cfg.analyzer_backend` 对应引擎可选的模型
pub async fn list_models(cfg: &AppConfig) -> Result<ModelList, String> {
    match cfg.analyzer_backend.as_str() {
        "agy" => Ok(live_or_builtin(
            query_cli(cfg, "agy", &["models"])
                .await
                .map(|raw| parse_agy_models(&raw)),
            &[
                "gemini-4-hydrogen-medium",
                "gemini-helium-medium",
                "gemini-4-carbon-medium",
                "gemini-4-neon-medium",
                "gemini-3.8-flash-high",
                "gemini-3.8-flash-medium",
                "gemini-3.8-flash-low",
            ],
            "gemini-4-hydrogen-medium",
        )),
        "codex" => Ok(live_or_builtin(
            query_cli(cfg, "codex", &["debug", "models"])
                .await
                .map(|raw| parse_codex_models(&raw)),
            &[
                "gpt-6.3-astra",
                "gpt-6.2-sol",
                "gpt-6.1-sol",
                "gpt-6.1-terra",
                "gpt-6-luna",
            ],
            "",
        )),
        // 这两个 CLI 没有列出模型的命令，使用官方文档中的别名，由 CLI 自行解析到当前版本
        "claude" => Ok(build_list(
            vec![
                opt("sonnet", "sonnet（均衡）"),
                opt("opus", "opus（复杂分析）"),
                opt("haiku", "haiku（速度最快）"),
                opt("fable", "fable（最难任务，较慢）"),
                opt("default", "default（账号默认）"),
            ],
            "sonnet",
            String::new(),
        )),
        "gemini" => Ok(build_list(
            vec![
                opt("auto", "auto（自动选择）"),
                opt("pro", "pro（复杂推理）"),
                opt("flash", "flash（快速均衡）"),
                opt("flash-lite", "flash-lite（速度最快）"),
            ],
            "auto",
            String::new(),
        )),
        "ollama" => {
            let (models, note) = match query_cli(cfg, "ollama", &["list"]).await {
                Ok(raw) => {
                    let models = parse_ollama_models(&raw);
                    let note = if models.is_empty() {
                        "本机 Ollama 还没有模型，请先执行 ollama pull 下载后刷新列表"
                    } else {
                        ""
                    };
                    (models, note.to_string())
                }
                Err(e) => (Vec::new(), format!("读取 Ollama 模型失败：{e}")),
            };
            Ok(build_list(models, "", note))
        }
        "openai_compatible" => {
            let models = query_openai_models(cfg).await?;
            let note = if models.is_empty() {
                "接口没有返回可用于对话的模型".to_string()
            } else {
                String::new()
            };
            Ok(build_list(models, "", note))
        }
        other => Err(format!("不支持的分析引擎类型：{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids(models: &[ModelOption]) -> Vec<&str> {
        models.iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn agy_keeps_only_model_ids() {
        let raw = "Available models:\n* gemini-3.8-flash-high\n  gemini-3.8-flash-low  Fast\n\nGemini 4 Neon\ngemini-3.8-flash-low\n";
        assert_eq!(
            ids(&parse_agy_models(raw)),
            ["gemini-3.8-flash-high", "gemini-3.8-flash-low"]
        );
    }

    #[test]
    fn agy_keeps_models_without_version_number() {
        let raw = "gemini-4-neon-medium\ngemini-helium-medium\ngemini-pro-orchestrator  Orchestrator (Carbon)\nbuilt-in models\n";
        assert_eq!(
            ids(&parse_agy_models(raw)),
            [
                "gemini-4-neon-medium",
                "gemini-helium-medium",
                "gemini-pro-orchestrator"
            ]
        );
    }

    #[test]
    fn codex_skips_hidden_models() {
        let raw = r#"{"models":[{"slug":"gpt-6.2-sol","visibility":"list"},{"slug":"codex-auto-review","visibility":"hide"}]}"#;
        assert_eq!(ids(&parse_codex_models(raw)), ["gpt-6.2-sol"]);
        assert!(parse_codex_models("not json").is_empty());
    }

    #[test]
    fn ollama_skips_header() {
        let raw = "NAME            ID      SIZE    MODIFIED\nqwen3:8b        abc     5.2 GB  2 days ago\n";
        assert_eq!(ids(&parse_ollama_models(raw)), ["qwen3:8b"]);
    }

    #[test]
    fn openai_skips_non_chat_models() {
        let val = json!({"data": [{"id": "gpt-4o-mini"}, {"id": "text-embedding-3-small"}, {"id": "deepseek-chat"}]});
        assert_eq!(ids(&parse_openai_models(&val)), ["deepseek-chat", "gpt-4o-mini"]);
    }

    #[test]
    fn failed_query_uses_builtin_list_with_note() {
        let list = live_or_builtin(Err("boom".to_string()), &["a-1", "b-2"], "b-2");
        assert_eq!(list.recommended, "b-2");
        assert_eq!(list.models.len(), 2);
        assert!(list.note.contains("boom"));
    }
}

use crate::config::AppConfig;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::time::{sleep, Duration};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JjMeInfo {
    pub service_version: String,
    pub app_name: String,
    pub tenant_name: String,
    pub scopes: Vec<String>,
    pub has_engine: bool,
    pub has_library: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JjLibrarySummary {
    pub code: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JjLibraryAskResult {
    pub enough: bool,
    pub answer: String,
    pub cites: Vec<String>,
}

pub fn normalize_base_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if let Some(stripped) = trimmed.strip_suffix("/core") {
        stripped.trim_end_matches('/').to_string()
    } else {
        trimmed.to_string()
    }
}

#[allow(dead_code)]
pub fn is_jj_ready(cfg: &AppConfig) -> bool {
    cfg.jj_enabled && !cfg.jj_base_url.trim().is_empty() && !cfg.jj_api_key.trim().is_empty()
}

fn build_client(timeout_sec: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_sec))
        .build()
        .map_err(|e| format!("初始化 jj-core HTTP 客户端失败: {e}"))
}

fn parse_envelope(status: reqwest::StatusCode, body: &str) -> Result<Value, String> {
    let val: Value = serde_json::from_str(body).map_err(|_| {
        let preview: String = body.chars().take(200).collect();
        format!("jj-core 返回非 JSON（HTTP {}）：{}", status.as_u16(), preview)
    })?;
    if !status.is_success() {
        let code = val["error"]["code"].as_str().unwrap_or("http_error");
        let msg = val["error"]["message"].as_str().unwrap_or("请求失败");
        let req_id = val["request_id"].as_str().unwrap_or("");
        return Err(format!(
            "jj-core 错误 [{code}]：{msg}{}",
            if req_id.is_empty() {
                String::new()
            } else {
                format!("（request_id={req_id}）")
            }
        ));
    }
    Ok(val.get("data").cloned().unwrap_or(val))
}

async fn request_json(
    cfg: &AppConfig,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
    timeout_sec: u64,
) -> Result<Value, String> {
    if cfg.jj_api_key.trim().is_empty() {
        return Err("未配置 jj-core API Key，请在「全局设置 → 鉴见平台 jj-core」填写".to_string());
    }
    let base = normalize_base_url(&cfg.jj_base_url);
    let url = format!("{base}{path}");
    let client = build_client(timeout_sec)?;

    let mut attempt = 0;
    loop {
        let mut req = client
            .request(method.clone(), &url)
            .bearer_auth(cfg.jj_api_key.trim())
            .header("User-Agent", "jianmian-desktop/0.8.0");
        if !cfg.jj_subject.trim().is_empty() {
            req = req.header("X-JJ-Subject", cfg.jj_subject.trim());
        }
        if let Some(ref b) = body {
            req = req.json(b);
        }

        let resp = req
            .send()
            .await
            .map_err(|e| format!("请求 jj-core ({url}) 失败: {e}"))?;

        let status = resp.status();
        if status.as_u16() == 429 && attempt < 2 {
            let wait_sec = resp
                .headers()
                .get("retry-after")
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(2)
                .min(15);
            attempt += 1;
            sleep(Duration::from_secs(wait_sec)).await;
            continue;
        }
        let text = resp.text().await.unwrap_or_default();
        return parse_envelope(status, &text);
    }
}

/// 验证服务存活（/healthz）与 Key 身份权限（/core/v1/me）
pub async fn check_connection(cfg: &AppConfig) -> Result<JjMeInfo, String> {
    let base = normalize_base_url(&cfg.jj_base_url);
    if base.is_empty() {
        return Err("请填写 jj-core 服务地址（如 http://127.0.0.1:9010）".to_string());
    }
    let client = build_client(10)?;
    let health_resp = client
        .get(format!("{base}/healthz"))
        .send()
        .await
        .map_err(|e| format!("无法连接 jj-core ({base}/healthz)：{e}"))?;
    let health_text = health_resp.text().await.unwrap_or_default();
    let health_val: Value = serde_json::from_str(&health_text).unwrap_or(Value::Null);
    let service_version = health_val["version"]
        .as_str()
        .unwrap_or("unknown")
        .to_string();

    if cfg.jj_api_key.trim().is_empty() {
        return Ok(JjMeInfo {
            service_version,
            app_name: "服务在线（未填 API Key）".to_string(),
            tenant_name: String::new(),
            scopes: vec![],
            has_engine: false,
            has_library: false,
        });
    }

    let data = request_json(cfg, reqwest::Method::GET, "/core/v1/me", None, 15).await?;
    let scopes: Vec<String> = data["key"]["scopes"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    Ok(JjMeInfo {
        service_version,
        app_name: data["app"]["name"].as_str().unwrap_or("已连接应用").to_string(),
        tenant_name: data["tenant"]["name"].as_str().unwrap_or("").to_string(),
        has_engine: scopes.iter().any(|s| s == "engine"),
        has_library: scopes.iter().any(|s| s == "library"),
        scopes,
    })
}

/// POST /core/v1/services/jd-parse（v2 口径，自动恢复模板红线项）
pub async fn jd_parse(cfg: &AppConfig, title: &str, jd: &str) -> Result<Value, String> {
    request_json(
        cfg,
        reqwest::Method::POST,
        "/core/v1/services/jd-parse",
        Some(json!({
            "title": title,
            "jd": jd,
            "score_scheme": "v2",
            "strict": false
        })),
        90,
    )
    .await
}

/// POST /core/v1/services/jd-optimize（结合 B-07 岗位模板一键优化 JD）
pub async fn jd_optimize(cfg: &AppConfig, title: &str, jd: &str) -> Result<Value, String> {
    request_json(
        cfg,
        reqwest::Method::POST,
        "/core/v1/services/jd-optimize",
        Some(json!({
            "title": title,
            "jd": jd
        })),
        90,
    )
    .await
}

/// POST /core/v1/services/resume-match（面前初筛匹配）
pub async fn resume_match(
    cfg: &AppConfig,
    profile: &Value,
    resume_md: &str,
) -> Result<Value, String> {
    request_json(
        cfg,
        reqwest::Method::POST,
        "/core/v1/services/resume-match",
        Some(json!({
            "profile": profile,
            "resume_md": resume_md
        })),
        90,
    )
    .await
}

/// POST /core/v1/services/questions（基于画像与初筛生成锚点情景面试题）
#[allow(dead_code)]
pub async fn interview_questions(
    cfg: &AppConfig,
    profile: &Value,
    resume_md: &str,
    assessment: Option<&Value>,
) -> Result<Value, String> {
    let mut payload = json!({
        "profile": profile,
        "resume_md": resume_md,
        "stream": false
    });
    if let Some(a) = assessment {
        payload["assessment"] = a.clone();
    }
    request_json(
        cfg,
        reqwest::Method::POST,
        "/core/v1/services/questions",
        Some(payload),
        90,
    )
    .await
}

/// POST /core/v1/services/interview-assess（面后引擎重算：FromScore → ToScore + Cleared + NewChecks）
pub async fn interview_assess(
    cfg: &AppConfig,
    candidate_name: &str,
    profile: &Value,
    assessment: Option<&Value>,
    notes_md: &str,
) -> Result<Value, String> {
    let mut payload = json!({
        "candidate": candidate_name,
        "profile": profile,
        "records": [
            {
                "round": "技术面试",
                "interviewer": cfg.jj_subject,
                "notes": notes_md
            }
        ]
    });
    if let Some(a) = assessment {
        payload["assessment"] = a.clone();
    }
    request_json(
        cfg,
        reqwest::Method::POST,
        "/core/v1/services/interview-assess",
        Some(payload),
        120,
    )
    .await
}

/// GET /core/v3/libraries（列出已订阅的 V3 知识库）
pub async fn list_libraries(cfg: &AppConfig) -> Result<Vec<JjLibrarySummary>, String> {
    let data = request_json(cfg, reqwest::Method::GET, "/core/v3/libraries", None, 20).await?;
    let arr = data["items"]
        .as_array()
        .or_else(|| data.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(arr
        .into_iter()
        .filter_map(|v| {
            Some(JjLibrarySummary {
                code: v["code"].as_str()?.to_string(),
                name: v["name"].as_str().unwrap_or("").to_string(),
                description: v["description"].as_str().unwrap_or("").to_string(),
            })
        })
        .collect())
}

/// POST /core/v3/libraries/{code}/ask（V3 知识库查证，严格遵循 enough=false 不编造）
pub async fn ask_library(
    cfg: &AppConfig,
    code: &str,
    question: &str,
) -> Result<JjLibraryAskResult, String> {
    let path = format!("/core/v3/libraries/{}/ask", code.trim());
    let data = request_json(
        cfg,
        reqwest::Method::POST,
        &path,
        Some(json!({ "question": question })),
        60,
    )
    .await?;
    let enough = data["enough"].as_bool().unwrap_or(false);
    let answer = data["answer"].as_str().unwrap_or("").to_string();
    let cites = data["cites"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    x.as_str()
                        .map(|s| s.to_string())
                        .or_else(|| x["title"].as_str().map(|s| s.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(JjLibraryAskResult {
        enough,
        answer,
        cites,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_base_url_cleanly() {
        assert_eq!(normalize_base_url("http://127.0.0.1:9010/"), "http://127.0.0.1:9010");
        assert_eq!(normalize_base_url("http://127.0.0.1:9010/core/"), "http://127.0.0.1:9010");
    }

    #[test]
    fn parses_error_envelope_with_code() {
        let body = r#"{"request_id":"req_1","error":{"code":"insufficient_scope","message":"missing engine"}}"#;
        let err = parse_envelope(reqwest::StatusCode::FORBIDDEN, body).unwrap_err();
        assert!(err.contains("insufficient_scope"));
        assert!(err.contains("req_1"));
    }
}

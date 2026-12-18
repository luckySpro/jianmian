use crate::cli_detect::find_binary;
use crate::config::AppConfig;
use crate::domain::{Candidate, DimensionScore, FiveScores, RadarSignal, Rubric, SuggestedQuestion};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Instant;
use tokio::process::Command;
use tokio::time::{timeout, Duration};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisResult {
    pub progress_summary: String,
    pub verdict: String,
    pub verdict_reason: String,
    pub scores: FiveScores,
    pub next_questions: Vec<SuggestedQuestion>,
    pub signals: Vec<RadarSignal>,
    pub engine: String,
    pub model: String,
    pub latency_ms: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedResumeMeta {
    pub name: String,
    pub age: String,
    pub tier: String,
    pub role_tag: String,
    pub summary: String,
    pub focus_points: Vec<String>,
    pub starter_questions: Vec<String>,
    pub resume_text: Option<String>,
}

fn has_effort_suffix(model: &str) -> bool {
    let lower = model.trim().to_lowercase();
    ["-none", "-low", "-medium", "-high", "-xhigh", "-max"]
        .iter()
        .any(|suf| lower.ends_with(suf))
}

fn resolve_bin(cfg: &AppConfig, default_name: &str) -> Result<String, String> {
    if !cfg.custom_cli_path.trim().is_empty() && cfg.analyzer_backend == default_name {
        let p = Path::new(cfg.custom_cli_path.trim());
        if p.is_file() {
            return Ok(p.display().to_string());
        }
    }
    find_binary(default_name)
        .map(|p| p.display().to_string())
        .ok_or_else(|| format!("未在本机 PATH 中找到 `{default_name}` CLI，请在设置页检测或填写可执行路径"))
}

/// 剥离 `<think>...</think>` 与 markdown 代码块，宽容提取 JSON 对象
pub fn extract_json_value(raw: &str) -> Result<Value, String> {
    let mut text = raw.trim().to_string();
    while let (Some(s), Some(e)) = (text.find("<think>"), text.find("</think>")) {
        if e > s {
            text.replace_range(s..e + 8, "");
        } else {
            break;
        }
    }
    let text = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        return Ok(v);
    }
    if let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) {
        if end > start {
            if let Ok(v) = serde_json::from_str::<Value>(&text[start..=end]) {
                return Ok(v);
            }
        }
    }
    let preview: String = text.chars().take(240).collect();
    Err(format!("无法从模型输出中解析 JSON，原文片段：{preview}"))
}

async fn run_command_with_timeout(
    bin: &str,
    args: &[String],
    timeout_sec: u64,
) -> Result<String, String> {
    let fut = Command::new(bin).args(args).output();
    let out = timeout(Duration::from_secs(timeout_sec), fut)
        .await
        .map_err(|_| format!("调用 `{bin}` 超时（>{timeout_sec}s）"))?
        .map_err(|e| format!("启动 `{bin}` 失败: {e}"))?;

    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        let short: String = detail.chars().take(360).collect();
        return Err(format!("`{bin}` 执行失败（exit {:?}）：{short}", out.status.code()));
    }
    Ok(if !stdout.is_empty() { stdout } else { stderr })
}

async fn run_openai_compatible(
    cfg: &AppConfig,
    system_prompt: &str,
    user_prompt: &str,
    timeout_sec: u64,
) -> Result<String, String> {
    if cfg.openai_api_key.trim().is_empty() {
        return Err("未配置 OpenAI 兼容 API Key，请在「模型与本地 CLI」设置页填写".to_string());
    }
    let base = cfg.openai_base_url.trim().trim_end_matches('/');
    let url = format!("{base}/chat/completions");
    let model = if cfg.openai_model.trim().is_empty() {
        cfg.text_model.trim()
    } else {
        cfg.openai_model.trim()
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_sec))
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))?;

    let payload = json!({
        "model": model,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_prompt }
        ],
        "temperature": 0.2
    });

    let resp = client
        .post(&url)
        .bearer_auth(cfg.openai_api_key.trim())
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("请求 {url} 失败: {e}"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let short: String = body.chars().take(300).collect();
        return Err(format!("API 返回 HTTP {status}：{short}"));
    }
    let data: Value = resp.json().await.map_err(|e| format!("解析 API 响应失败: {e}"))?;
    data["choices"][0]["message"]["content"]
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "API 响应缺少 choices[0].message.content".to_string())
}

/// 统一调用当前配置的 AI 引擎（支持 agy / claude / codex / gemini / ollama / openai_compatible）
pub async fn invoke_llm(
    cfg: &AppConfig,
    model_override: Option<&str>,
    system_prompt: &str,
    user_prompt: &str,
    add_dir: Option<&Path>,
    timeout_sec: u64,
) -> Result<String, String> {
    let model = model_override
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(cfg.text_model.trim());
    let combined_prompt = format!("{system_prompt}\n\n{user_prompt}");

    match cfg.analyzer_backend.as_str() {
        "agy" => {
            let bin = resolve_bin(cfg, "agy")?;
            let mut args = vec![
                "-p".to_string(),
                combined_prompt,
                "--output-format".to_string(),
                "json".to_string(),
                "--disable-slash-commands".to_string(),
                "--model".to_string(),
                model.to_string(),
                "--no-server".to_string(),
                "--dangerously-skip-permissions".to_string(),
                "--print-timeout".to_string(),
                format!("{timeout_sec}s"),
            ];
            if !has_effort_suffix(model) {
                args.push("--effort".to_string());
                args.push("low".to_string());
            }
            if let Some(dir) = add_dir {
                args.push("--add-dir".to_string());
                args.push(dir.display().to_string());
            }
            let raw = run_command_with_timeout(&bin, &args, timeout_sec + 10).await?;
            // agy --output-format json 返回 envelope: {"response": "...", ...}
            if let Ok(env_val) = serde_json::from_str::<Value>(&raw) {
                if let Some(resp_str) = env_val.get("response").and_then(|v| v.as_str()) {
                    return Ok(resp_str.to_string());
                }
            }
            Ok(raw)
        }
        "claude" => {
            let bin = resolve_bin(cfg, "claude")?;
            let mut args = vec!["-p".to_string(), combined_prompt];
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            run_command_with_timeout(&bin, &args, timeout_sec).await
        }
        "codex" => {
            let bin = resolve_bin(cfg, "codex")?;
            let mut args = vec!["exec".to_string(), combined_prompt];
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            run_command_with_timeout(&bin, &args, timeout_sec).await
        }
        "gemini" => {
            let bin = resolve_bin(cfg, "gemini")?;
            let mut args = vec!["-p".to_string(), combined_prompt];
            if !model.is_empty() {
                args.push("-m".to_string());
                args.push(model.to_string());
            }
            run_command_with_timeout(&bin, &args, timeout_sec).await
        }
        "ollama" => {
            let bin = resolve_bin(cfg, "ollama")?;
            let args = vec!["run".to_string(), model.to_string(), combined_prompt];
            run_command_with_timeout(&bin, &args, timeout_sec).await
        }
        "openai_compatible" => {
            run_openai_compatible(cfg, system_prompt, user_prompt, timeout_sec).await
        }
        other => Err(format!("不支持的分析引擎类型：{other}")),
    }
}

fn render_rubric(r: &Rubric) -> String {
    let qs = if r.custom_questions.is_empty() {
        "- （无指定母题，请结合简历自由抽检）".to_string()
    } else {
        r.custom_questions
            .iter()
            .map(|q| format!("- {q}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "【本次招聘核心目标】\n- 目标岗位：{}\n- 培养定位：{}\n- 性格与偏好：{}\n- 务实标准：{}\n\n【建议贯穿全场的通用母题】\n{}",
        r.role_title, r.core_goal, r.key_traits, r.pragmatic_bar, qs
    )
}

fn build_system_prompt(cand: &Candidate, rubric: &Rubric) -> String {
    let focus = cand
        .focus_points
        .iter()
        .map(|p| format!("- {p}"))
        .collect::<Vec<_>>()
        .join("\n");
    let resume_excerpt: String = cand.resume_text.chars().take(12000).collect();
    format!(
        "你是一位实战派技术面试副驾（站在面试官旁边实时递纸条）。\n\
        【输出纪律】\n\
        1. 简短、犀利、可立刻照着念！面试官只有 2 秒钟扫一眼。\n\
        2. 若候选人回答和简历存在出入或回避关键细节，立刻在 resume_checks 标出。\n\
        3. next_questions 给 2 条最值钱的下一步追问（大白话短句）。\n\
        4. 只输出合法 JSON，不要输出 markdown 代码块或额外说明。\n\n\
        {}\n\n\
        【当前候选人档案】\n\
        姓名：{}（{}）｜场次：{}｜初评：{}（{}）\n\
        初步画像：{}\n\
        重点核查项：\n{}\n\n\
        【简历正文】\n{}",
        render_rubric(rubric),
        cand.name,
        cand.age,
        cand.slot,
        cand.tier,
        cand.role_tag,
        cand.summary,
        focus,
        resume_excerpt
    )
}

fn read_dim(v: &Value, key: &str, fallback: &DimensionScore) -> DimensionScore {
    let obj = &v[key];
    let score = obj["score"]
        .as_f64()
        .map(|x| (x as f32).clamp(1.0, 10.0))
        .unwrap_or(fallback.score);
    let note = obj["note"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&fallback.note)
        .to_string();
    DimensionScore { score, note }
}

/// 实时分析逐字稿，返回下一句追问、五维评分、核验雷达与定性
pub async fn analyze_live(
    cfg: &AppConfig,
    cand: &Candidate,
    rubric: &Rubric,
) -> Result<AnalysisResult, String> {
    let start = Instant::now();
    let transcript = if cand.utterances.is_empty() {
        "（暂无对话内容，请基于简历给出最推荐的开场 2 问）".to_string()
    } else {
        cand.utterances
            .iter()
            .rev()
            .take(80)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|u| {
                let role = if u.role == "interviewer" { "面试官" } else { "候选人" };
                format!("[{}] {}: {}", u.ts, role, u.text)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let sys = build_system_prompt(cand, rubric);
    let user = format!(
        "以下是实时面试逐字稿：\n{transcript}\n\n\
        请严格输出如下 JSON：\n\
        {{\n\
          \"progress_summary\": \"一句话总结当前聊到哪、整体印象\",\n\
          \"resume_checks\": [{{\"tag\": \"亮点|存疑|矛盾\", \"point\": \"简洁结论(<=20字)\", \"evidence\": \"依据(<=40字)\"}}],\n\
          \"next_questions\": [{{\"category\": \"专业抽检|AI真伪|态度试探|FDE潜质|诚实度\", \"question\": \"直接可问出口的短句\", \"why\": \"想测什么(<=20字)\"}}],\n\
          \"scores\": {{\n\
            \"tech_base\": {{\"score\": 6, \"note\": \"短评\"}},\n\
            \"ai_leverage\": {{\"score\": 6, \"note\": \"短评\"}},\n\
            \"coachable\": {{\"score\": 6, \"note\": \"短评\"}},\n\
            \"grit\": {{\"score\": 6, \"note\": \"短评\"}},\n\
            \"fde_pm\": {{\"score\": 6, \"note\": \"短评\"}}\n\
          }},\n\
          \"verdict\": \"强烈推荐|重点推进|继续追问|谨慎/淘汰\",\n\
          \"verdict_reason\": \"一句话定性理由\"\n\
        }}"
    );

    let raw = invoke_llm(cfg, Some(&cfg.text_model), &sys, &user, None, 90).await?;
    let val = extract_json_value(&raw)?;

    let scores_val = &val["scores"];
    let scores = FiveScores {
        tech_base: read_dim(scores_val, "tech_base", &cand.scores.tech_base),
        ai_leverage: read_dim(scores_val, "ai_leverage", &cand.scores.ai_leverage),
        coachable: read_dim(scores_val, "coachable", &cand.scores.coachable),
        grit: read_dim(scores_val, "grit", &cand.scores.grit),
        fde_pm: read_dim(scores_val, "fde_pm", &cand.scores.fde_pm),
    };

    let next_questions = val["next_questions"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let q = item["question"].as_str()?.trim().to_string();
                    if q.is_empty() {
                        return None;
                    }
                    Some(SuggestedQuestion {
                        category: item["category"].as_str().unwrap_or("追问").to_string(),
                        question: q,
                        why: item["why"].as_str().unwrap_or("").to_string(),
                        asked: false,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let signals = val["resume_checks"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let tag = item["tag"].as_str().unwrap_or("存疑");
                    let kind = match tag {
                        "亮点" => "ok",
                        "矛盾" => "danger",
                        _ => "warn",
                    };
                    let point = item["point"].as_str()?.trim();
                    let evidence = item["evidence"].as_str().unwrap_or("").trim();
                    Some(RadarSignal {
                        kind: kind.to_string(),
                        title: format!("{tag} · {point}"),
                        detail: evidence.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(AnalysisResult {
        progress_summary: val["progress_summary"]
            .as_str()
            .unwrap_or(&cand.progress_summary)
            .to_string(),
        verdict: val["verdict"].as_str().unwrap_or(&cand.verdict).to_string(),
        verdict_reason: val["verdict_reason"].as_str().unwrap_or("").to_string(),
        scores,
        next_questions,
        signals,
        engine: cfg.analyzer_backend.clone(),
        model: if cfg.analyzer_backend == "openai_compatible" {
            cfg.openai_model.clone()
        } else {
            cfg.text_model.clone()
        },
        latency_ms: start.elapsed().as_millis(),
    })
}

/// 结合 Rubric 调用 AI 解析 PDF 简历（支持扫描件经 agy read_file 视觉识别）
pub async fn parse_resume_ai(
    cfg: &AppConfig,
    cand: &Candidate,
    rubric: &Rubric,
) -> Result<ParsedResumeMeta, String> {
    let is_scanned = cand.resume_text.trim().chars().count() < 120;
    let pdf_path = Path::new(&cand.resume_pdf);
    let rubric_txt = render_rubric(rubric);

    let (prompt, add_dir) = if is_scanned && cfg.analyzer_backend == "agy" && pdf_path.is_file() {
        (
            format!(
                "请先调用 `read_file` 阅读扫描版简历 PDF：{}，识别全部文字并生成面试速查手卡。\n\n{}\n\n\
                只输出合法 JSON：\n\
                {{\"resume_text\":\"完整正文\",\"name\":\"姓名\",\"age\":\"24岁\",\"tier\":\"S|A+|A|A-|B+|B|B-|C\",\"role_tag\":\"6-10字标签\",\"summary\":\"2-3句摘要\",\"focus_points\":[\"核查1\",\"核查2\",\"核查3\"],\"starter_questions\":[\"问题1\",\"问题2\",\"问题3\"]}}",
                pdf_path.display(),
                rubric_txt
            ),
            pdf_path.parent(),
        )
    } else {
        let excerpt: String = cand.resume_text.chars().take(16000).collect();
        (
            format!(
                "请根据以下简历全文与招聘标准，提炼结构化面试速查手卡。\n\n{}\n\n【简历原文】\n{}\n\n\
                只输出合法 JSON：\n\
                {{\"name\":\"姓名\",\"age\":\"年龄\",\"tier\":\"S|A+|A|A-|B+|B|B-|C\",\"role_tag\":\"6-10字标签\",\"summary\":\"2-3句摘要\",\"focus_points\":[\"核查1\",\"核查2\",\"核查3\"],\"starter_questions\":[\"问题1\",\"问题2\",\"问题3\"]}}",
                rubric_txt, excerpt
            ),
            None,
        )
    };

    let raw = invoke_llm(
        cfg,
        Some(&cfg.parse_model),
        "你是资深技术招聘助手，只输出合法 JSON。",
        &prompt,
        add_dir,
        120,
    )
    .await?;
    let val = extract_json_value(&raw)?;

    let to_vec = |k: &str| -> Vec<String> {
        val[k]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    };

    Ok(ParsedResumeMeta {
        name: val["name"].as_str().unwrap_or(&cand.name).trim().to_string(),
        age: val["age"].as_str().unwrap_or(&cand.age).trim().to_string(),
        tier: val["tier"].as_str().unwrap_or(&cand.tier).trim().to_string(),
        role_tag: val["role_tag"].as_str().unwrap_or(&cand.role_tag).trim().to_string(),
        summary: val["summary"].as_str().unwrap_or(&cand.summary).trim().to_string(),
        focus_points: to_vec("focus_points"),
        starter_questions: to_vec("starter_questions"),
        resume_text: val["resume_text"].as_str().map(|s| s.trim().to_string()),
    })
}

/// 生成 6 节结构化 Markdown 终评报告
pub async fn generate_final_report(
    cfg: &AppConfig,
    cand: &Candidate,
    rubric: &Rubric,
) -> Result<String, String> {
    let transcript = if cand.utterances.is_empty() {
        "（无录音文字记录）".to_string()
    } else {
        cand.utterances
            .iter()
            .map(|u| {
                let role = if u.role == "interviewer" { "面试官" } else { "候选人" };
                format!("[{}] {}: {}", u.ts, role, u.text)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let sys = build_system_prompt(cand, rubric);
    let user = format!(
        "面试已结束，请为候选人 **{}** 输出一份结构化中文 Markdown 面评纪要（不要用 ```markdown 包裹）。\n\n\
        【完整对话记录】\n{}\n\n\
        【当前五维评分参考】\n{}\n\n\
        请严格包含以下 6 个章节：\n\
        ## 1. 一句话结论与录用建议（含建议等级 S~C 与定位）\n\
        ## 2. 核心亮点（结合面试原话举证）\n\
        ## 3. 疑点 / 水分 / 风险核查结果\n\
        ## 4. 五维评分表（技术底子 / AI驾驭度 / 听话务实 / 吃苦抗压 / FDE与PM潜质）\n\
        ## 5. 若推进二面/发 Offer，需要进一步确认的关键事项\n\
        ## 6. 建议入职后前 30 天培养路径",
        cand.name,
        transcript,
        serde_json::to_string(&cand.scores).unwrap_or_default()
    );
    invoke_llm(cfg, Some(&cfg.text_model), &sys, &user, None, 120).await
}

/// Track B：使用 agy 精听归档 MP3 原声，产出语气信号与 ASR 误听纠错
pub async fn analyze_audio_file(
    cfg: &AppConfig,
    audio_path: &str,
    cand: &Candidate,
) -> Result<Vec<RadarSignal>, String> {
    if cfg.analyzer_backend != "agy" {
        return Err("原声精听校准当前仅支持 Antigravity CLI (agy) 引擎".to_string());
    }
    let p = Path::new(audio_path);
    if !p.is_file() {
        return Err(format!("找不到录音文件：{audio_path}"));
    }
    let prompt = format!(
        "请调用 `read_file` 亲耳精听候选人 {} 的面试录音：{}。\n\
        重点检查：1) ASR 误听的专业名词纠错；2) 候选人回答时的语气信号（犹豫/照念/自信/情绪波动）；3) 风险预警。\n\
        只输出合法 JSON：\n\
        {{\"signals\":[{{\"kind\":\"ok|warn|danger\",\"title\":\"标签·简述(<=18字)\",\"detail\":\"具体时间点与依据(<=50字)\"}}]}}",
        cand.name,
        p.display()
    );
    let raw = invoke_llm(
        cfg,
        Some(&cfg.audio_model),
        "你是专业面试原声质检员，只输出合法 JSON。",
        &prompt,
        p.parent(),
        150,
    )
    .await?;
    let val = extract_json_value(&raw)?;
    let list = val["signals"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    Some(RadarSignal {
                        kind: item["kind"].as_str().unwrap_or("warn").to_string(),
                        title: item["title"].as_str()?.to_string(),
                        detail: item["detail"].as_str().unwrap_or("").to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(list)
}

/// 设置页一键连通性探针
pub async fn test_engine(cfg: &AppConfig) -> Result<String, String> {
    let start = Instant::now();
    let raw = invoke_llm(
        cfg,
        Some(&cfg.text_model),
        "Reply strictly with: {\"ok\": true}",
        "ping",
        None,
        35,
    )
    .await?;
    let ms = start.elapsed().as_millis();
    let preview: String = raw.trim().chars().take(80).collect();
    Ok(format!(
        "连接成功（{} · {} · {}ms）回复：{}",
        cfg.analyzer_backend,
        if cfg.analyzer_backend == "openai_compatible" {
            &cfg.openai_model
        } else {
            &cfg.text_model
        },
        ms,
        preview
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_json_strips_think_and_markdown() {
        let sample = "<think>reasoning here</think>\n```json\n{\"ok\": true, \"score\": 8}\n```";
        let v = extract_json_value(sample).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["score"], 8);
    }
}

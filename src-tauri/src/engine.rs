use crate::cli_detect::find_binary;
use crate::config::AppConfig;
use crate::domain::{conclusion_label, round_label, Candidate, build_dimensions, default_dimensions, dim_score, score_text, weighted_avg, DimensionScore, RadarSignal, Rubric, ScoreDimension, Scores, SuggestedQuestion};
use crate::qwen;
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
    pub scores: Scores,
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
    pub scores: Scores,
}

fn has_effort_suffix(model: &str) -> bool {
    let lower = model.trim().to_lowercase();
    ["-none", "-minimal", "-low", "-medium", "-high", "-xhigh", "-max"]
        .iter()
        .any(|suf| lower.ends_with(suf))
}

pub(crate) fn resolve_bin(cfg: &AppConfig, default_name: &str) -> Result<String, String> {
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

pub(crate) async fn run_command_with_timeout(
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

/// 模型回复，以及实际完成调用的引擎与模型（兜底时与主引擎不同）
pub struct LlmReply {
    pub text: String,
    pub engine: String,
    pub model: String,
    /// 使用了兜底时的说明，否则为空
    pub fallback_note: String,
}

pub async fn invoke_llm(
    cfg: &AppConfig,
    model_override: Option<&str>,
    system_prompt: &str,
    user_prompt: &str,
    add_dir: Option<&Path>,
    timeout_sec: u64,
) -> Result<String, String> {
    invoke_llm_traced(cfg, model_override, system_prompt, user_prompt, add_dir, timeout_sec)
        .await
        .map(|r| r.text)
}

/// 统一调用当前配置的 AI 引擎；主引擎失败时依次用千问、OpenAI 兼容接口兜底。
/// 需要读取本机文件（add_dir）的任务不走这里的兜底
pub async fn invoke_llm_traced(
    cfg: &AppConfig,
    model_override: Option<&str>,
    system_prompt: &str,
    user_prompt: &str,
    add_dir: Option<&Path>,
    timeout_sec: u64,
) -> Result<LlmReply, String> {
    let primary = invoke_llm_once(
        cfg,
        model_override,
        system_prompt,
        user_prompt,
        add_dir,
        timeout_sec,
    )
    .await;
    let mut errors = match primary {
        Ok(text) => {
            let model = if cfg.analyzer_backend == "openai_compatible" {
                &cfg.openai_model
            } else {
                model_override.unwrap_or(&cfg.text_model)
            };
            return Ok(LlmReply {
                text,
                engine: cfg.analyzer_backend.clone(),
                model: model.to_string(),
                fallback_note: String::new(),
            });
        }
        Err(e) => e,
    };
    if add_dir.is_none() && qwen::is_ready(cfg) {
        match qwen::chat(cfg, system_prompt, user_prompt, timeout_sec).await {
            Ok(text) => {
                return Ok(LlmReply {
                    text,
                    engine: "千问兜底".to_string(),
                    model: cfg.qwen_text_model.clone(),
                    fallback_note: format!("主引擎不可用，已由千问完成（{errors}）"),
                })
            }
            Err(e) => errors = format!("{errors}；千问兜底也失败：{e}"),
        }
    }
    if cfg.analyzer_backend != "openai_compatible"
        && !cfg.openai_api_key.trim().is_empty()
        && add_dir.is_none()
    {
        match run_openai_compatible(cfg, system_prompt, user_prompt, timeout_sec).await {
            Ok(text) => {
                return Ok(LlmReply {
                    text,
                    engine: "OpenAI 兼容兜底".to_string(),
                    model: cfg.openai_model.clone(),
                    fallback_note: format!("主引擎不可用，已由 OpenAI 兼容接口完成（{errors}）"),
                })
            }
            Err(e) => errors = format!("{errors}；OpenAI 兼容兜底也失败：{e}"),
        }
    }
    Err(errors)
}

async fn invoke_llm_once(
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
            // Orchestrator 没有思考强度选项
            if !has_effort_suffix(model) && !model.contains("orchestrator") {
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
        {}\
        【简历正文】\n{}",
        render_rubric(rubric),
        cand.name,
        cand.age,
        cand.slot,
        cand.tier,
        cand.role_tag,
        cand.summary,
        focus,
        render_rounds(cand),
        resume_excerpt
    )
}

/// 当前轮次与前面轮次的结论，让后续轮次接着问，而不是从头再来
fn render_rounds(cand: &Candidate) -> String {
    let mut out = format!("【当前轮次】{}\n", round_label(&cand.current_round));
    for r in &cand.rounds {
        out.push_str(&format!(
            "【{}结果】结论：{}；定性：{}；小结：{}\n",
            round_label(&r.key),
            conclusion_label(&r.conclusion),
            r.verdict,
            r.progress_summary
        ));
        for s in r.signals.iter().filter(|s| s.is_open_doubt() || !s.resolution.is_empty()) {
            out.push_str(&s.to_line());
            out.push('\n');
        }
    }
    out.push('\n');
    out
}

/// 评分维度清单，写进提示词
fn render_dims(dims: &[ScoreDimension]) -> String {
    let total: f32 = dims.iter().map(|d| d.weight).sum();
    let mut out = String::from(
        "【本岗位评分维度（只按这些维度评分和定性，权重越高越重要；岗位没列出的能力不打分，也不因此扣分）】",
    );
    for d in dims {
        let weight = if d.weight > 0.0 && total > 0.0 {
            format!("权重 {:.0}%", d.weight / total * 100.0)
        } else {
            "仅供参考，不计入均分".to_string()
        };
        out.push_str(&format!("\n- {}（{}，字段 {}）", d.name, weight, d.key));
        if !d.criteria.trim().is_empty() {
            out.push_str(&format!("：{}", d.criteria.trim()));
        }
    }
    out
}

/// 输出 JSON 里 scores 部分的模板
fn scores_template(dims: &[ScoreDimension], note: &str) -> String {
    let fields: serde_json::Map<String, Value> = dims
        .iter()
        .map(|d| (d.key.clone(), json!({ "score": 0, "note": note })))
        .collect();
    Value::Object(fields).to_string()
}

/// 按岗位维度读取 AI 返回的评分
fn read_scores(v: &Value, dims: &[ScoreDimension], current: &Scores) -> Scores {
    dims.iter()
        .map(|d| (d.key.clone(), read_dim(v, d, &dim_score(current, d))))
        .collect()
}

fn read_dim(v: &Value, dim: &ScoreDimension, fallback: &DimensionScore) -> DimensionScore {
    // 模型偶尔会用维度名称而不是字段名作键
    let obj = v.get(&dim.key).unwrap_or(&v[dim.name.as_str()]);
    let raw_score = obj["score"].as_f64();
    let score = match raw_score {
        Some(x) if x <= 0.05 => {
            // 若本轮未聊到返回 0，保留已有的简历初评/上轮实测基准分，不被归零抹掉
            if fallback.score > 0.05 {
                fallback.score
            } else {
                0.0
            }
        }
        Some(x) => (x as f32).clamp(1.0, 10.0),
        None => fallback.score,
    };
    let note = match raw_score {
        Some(x) if x <= 0.05 && fallback.score > 0.05 => fallback.note.clone(),
        _ => obj["note"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&fallback.note)
            .to_string(),
    };
    DimensionScore { score, note }
}

/// 实时分析逐字稿，返回下一句追问、各维度评分、核验雷达与定性（受全局设置中 5 项出题策略驱动）
pub async fn analyze_live(
    cfg: &AppConfig,
    cand: &Candidate,
    rubric: &Rubric,
    elapsed_sec: u32,
) -> Result<AnalysisResult, String> {
    let dims = rubric.dims();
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

    let audio_notes = if cand.signals.is_empty() {
        String::new()
    } else {
        let joined = cand
            .signals
            .iter()
            .take(6)
            .map(|s| s.to_line())
            .collect::<Vec<_>>()
            .join("\n");
        format!("\n\n【Track B 原声校准与核验提示（请重点采信并回灌）】\n{joined}")
    };

    // 1. 面试节奏阶段感知
    let target_sec = (cfg.q_target_duration_min.max(10) * 60) as f32;
    let progress = (elapsed_sec as f32) / target_sec;
    let stage_hint = if elapsed_sec == 0 {
        "【面试节奏】尚未计时，可按开场核验或当前对话深度自然推进。".to_string()
    } else if progress < 0.25 {
        format!(
            "【面试节奏】已进行 {}分{}秒 / 预计{}分钟（前段：破冰与简历核心项目真实性核验）。",
            elapsed_sec / 60,
            elapsed_sec % 60,
            cfg.q_target_duration_min
        )
    } else if progress < 0.75 {
        format!(
            "【面试节奏】已进行 {}分{}秒 / 预计{}分钟（中段：针对具体项目与高权重评分维度做多轮递进深挖）。",
            elapsed_sec / 60,
            elapsed_sec % 60,
            cfg.q_target_duration_min
        )
    } else {
        format!(
            "【面试节奏】已进行 {}分{}秒 / 预计{}分钟（后段收口：优先补齐未覆盖母题、仍待评的维度与预期确认）。",
            elapsed_sec / 60,
            elapsed_sec % 60,
            cfg.q_target_duration_min
        )
    };

    // 2. 已问历史防重复
    let asked_block = if cfg.q_avoid_repeat && !cand.asked_questions.is_empty() {
        let joined = cand
            .asked_questions
            .iter()
            .rev()
            .take(15)
            .map(|q| format!("- {q}"))
            .collect::<Vec<_>>()
            .join("\n");
        format!("\n\n【已问过的问题（严禁重复或换壳重问）】\n{joined}")
    } else {
        String::new()
    };

    // 3. 母题覆盖率 & 评分维度盲区自动补盲
    let blindspot_block = if cfg.q_auto_fill_blindspots {
        let uncovered_qs: Vec<&String> = rubric
            .custom_questions
            .iter()
            .filter(|q| !cand.covered_rubric_questions.contains(q))
            .collect();
        let mut blind_dims = Vec::new();
        for d in &dims {
            let dim = dim_score(&cand.scores, d);
            if dim.score <= 0.05 || dim.note.contains("待考察") || dim.note.contains("暂未考察") {
                blind_dims.push(d.name.as_str());
            }
        }
        let mut s = String::new();
        if !uncovered_qs.is_empty() {
            let list = uncovered_qs
                .iter()
                .map(|q| format!("- {q}"))
                .collect::<Vec<_>>()
                .join("\n");
            s.push_str(&format!("\n\n【尚未覆盖的必问母题（请找时机切入）】\n{list}"));
        }
        if !blind_dims.is_empty() {
            s.push_str(&format!(
                "\n\n【当前评分盲区维度（优先出题补齐区分度）】{}",
                blind_dims.join("、")
            ));
        }
        s
    } else {
        String::new()
    };

    // 已提示过的存疑：避免每次刷新都换个说法重复报同一个问题
    let known_doubts = cand
        .signals
        .iter()
        .filter(|s| s.is_open_doubt() || !s.resolution.is_empty())
        .take(16)
        .map(|s| s.to_line())
        .collect::<Vec<_>>()
        .join("\n");
    let doubt_block = if known_doubts.is_empty() {
        String::new()
    } else {
        format!("\n\n【已提示过的存疑（resume_checks 只写新发现，不要换说法重复；未处理的优先安排追问）】\n{known_doubts}")
    };

    // 4. 双轨出题要求 & 判别要点 & 自定义纪律
    let mut strategy_rules = Vec::new();
    if cfg.q_dual_track_mode {
        strategy_rules.push("next_questions 必须固定输出 2 条互补追问：第 1 条 kind=\"deep_dive\"（顺着候选人刚才回答再往下刨一层技术/实战细节），第 2 条 kind=\"blindspot\"（切入未覆盖母题、简历疑点或空白评分维度）。");
    }
    if cfg.q_include_watch_for {
        strategy_rules.push("每条追问必须填写 watch_for 字段，格式为「绿旗：真懂的回答特征｜红旗：背八股或硬编的露馅信号」（<=40字）。");
    }
    let custom_extra = cfg.q_custom_rules.trim();
    let strategy_block = if strategy_rules.is_empty() && custom_extra.is_empty() {
        String::new()
    } else {
        let mut txt = String::from("\n\n【本次出题策略指令】\n");
        for r in strategy_rules {
            txt.push_str("- ");
            txt.push_str(r);
            txt.push('\n');
        }
        if !custom_extra.is_empty() {
            txt.push_str("- 自定义补充纪律：");
            txt.push_str(custom_extra);
            txt.push('\n');
        }
        txt
    };

    let baseline = dims
        .iter()
        .map(|d| {
            let s = dim_score(&cand.scores, d);
            if s.score > 0.05 {
                format!("- {}: {:.1} ({})", d.name, s.score, s.note)
            } else {
                format!("- {}: 待评", d.name)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let baseline_block = format!(
        "\n\n{}\n\n【当前评分基准（来自简历初评或上轮实测，请在对话中动态重计）】\n{baseline}\n\
        重计规则：对话中已验证的维度请结合实测表现果断加减分并更新简短依据（实测更强就加分，露馅/注水就扣分）；本轮尚未聊到的维度请保留基准分（原待评填 0）。",
        render_dims(&dims),
    );
    let categories = dims
        .iter()
        .map(|d| d.name.as_str())
        .chain(["诚实度"])
        .collect::<Vec<_>>()
        .join("|");
    let scores_tpl = scores_template(&dims, "短评（未考察填0）");

    let sys = build_system_prompt(cand, rubric);
    let user = format!(
        "{stage_hint}{baseline_block}{asked_block}{blindspot_block}{doubt_block}{strategy_block}\n\n以下是实时面试逐字稿：\n{transcript}{audio_notes}\n\n\
        请严格输出如下 JSON：\n\
        {{\n\
          \"progress_summary\": \"一句话总结当前聊到哪、整体印象\",\n\
          \"resume_checks\": [{{\"tag\": \"亮点|存疑|矛盾\", \"point\": \"简洁结论(<=20字)\", \"evidence\": \"依据(<=40字)\"}}],\n\
          \"next_questions\": [{{\"kind\": \"deep_dive|blindspot\", \"category\": \"{categories}\", \"question\": \"直接可问出口的短句\", \"why\": \"想测什么(<=20字)\", \"watch_for\": \"绿旗：...｜红旗：...\"}}],\n\
          \"scores\": {scores_tpl},\n\
          \"verdict\": \"强烈推荐|重点推进|继续追问|谨慎/淘汰\",\n\
          \"verdict_reason\": \"一句话定性理由\"\n\
        }}"
    );

    let reply = invoke_llm_traced(cfg, Some(&cfg.text_model), &sys, &user, None, 90).await?;
    let val = extract_json_value(&reply.text)?;

    let scores = read_scores(&val["scores"], &dims, &cand.scores);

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
                        watch_for: item["watch_for"].as_str().unwrap_or("").to_string(),
                        kind: item["kind"].as_str().unwrap_or("").to_string(),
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
                        ..Default::default()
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
        engine: reply.engine,
        model: reply.model,
        latency_ms: start.elapsed().as_millis(),
    })
}

/// 结合 Rubric 调用 AI 解析简历（支持 PDF 扫描件经 agy read_file 视觉识别）
pub async fn parse_resume_ai(
    cfg: &AppConfig,
    cand: &Candidate,
    rubric: &Rubric,
) -> Result<ParsedResumeMeta, String> {
    let pdf_path = Path::new(&cand.resume_pdf);
    // 只有 PDF 才可能是扫描件；Word / Markdown 正文再短也直接走文本解析
    let is_scanned = crate::doc_text::file_ext(pdf_path) == "pdf"
        && cand.resume_text.trim().chars().count() < 120;
    let dims = rubric.dims();
    let rubric_txt = format!("{}\n\n{}", render_rubric(rubric), render_dims(&dims));
    let scores_tpl = scores_template(&dims, "依据，或「简历未体现」");

    let (prompt, add_dir) = if is_scanned && cfg.analyzer_backend == "agy" && pdf_path.is_file() {
        (
            format!(
                "请先调用 `read_file` 阅读扫描版简历 PDF：{}，识别全部文字并生成面试速查手卡与各维度初评参考分（简历有证据的给1-10分，简历完全未体现的维度 score 填 0 且 note 填「简历未体现」）。\n\n{}\n\n\
                只输出合法 JSON：\n\
                {{\"resume_text\":\"完整正文\",\"name\":\"姓名\",\"age\":\"24岁\",\"tier\":\"S|A+|A|A-|B+|B|B-|C\",\"role_tag\":\"6-10字标签\",\"summary\":\"2-3句摘要\",\"focus_points\":[\"核查1\",\"核查2\",\"核查3\"],\"starter_questions\":[\"问题1\",\"问题2\",\"问题3\"],\"scores\":{scores_tpl}}}",
                pdf_path.display(),
                rubric_txt
            ),
            pdf_path.parent(),
        )
    } else {
        let excerpt: String = cand.resume_text.chars().take(16000).collect();
        (
            format!(
                "请根据以下简历全文与招聘标准，提炼结构化面试速查手卡与各维度初评参考分（简历有事实依据的给1-10分，简历未体现的维度 score 填 0 且 note 填「简历未体现」）。\n\n{}\n\n【简历原文】\n{}\n\n\
                只输出合法 JSON：\n\
                {{\"name\":\"姓名\",\"age\":\"年龄\",\"tier\":\"S|A+|A|A-|B+|B|B-|C\",\"role_tag\":\"6-10字标签\",\"summary\":\"2-3句摘要\",\"focus_points\":[\"核查1\",\"核查2\",\"核查3\"],\"starter_questions\":[\"问题1\",\"问题2\",\"问题3\"],\"scores\":{scores_tpl}}}",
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

    let scores = read_scores(&val["scores"], &dims, &Scores::new());

    Ok(ParsedResumeMeta {
        name: val["name"].as_str().unwrap_or(&cand.name).trim().to_string(),
        age: val["age"].as_str().unwrap_or(&cand.age).trim().to_string(),
        tier: val["tier"].as_str().unwrap_or(&cand.tier).trim().to_string(),
        role_tag: val["role_tag"].as_str().unwrap_or(&cand.role_tag).trim().to_string(),
        summary: val["summary"].as_str().unwrap_or(&cand.summary).trim().to_string(),
        focus_points: to_vec("focus_points"),
        starter_questions: to_vec("starter_questions"),
        resume_text: val["resume_text"].as_str().map(|s| s.trim().to_string()),
        scores,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FinalReport {
    pub report_md: String,
    pub fallback_note: String,
}

/// 生成 6 节结构化 Markdown 终评报告
pub async fn generate_final_report(
    cfg: &AppConfig,
    cand: &Candidate,
    rubric: &Rubric,
) -> Result<FinalReport, String> {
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
    let audio_review_block = if cand.signals.is_empty() {
        "（暂无原声对照复核条目）".to_string()
    } else {
        cand.signals
            .iter()
            .map(|s| s.to_line())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let sys = build_system_prompt(cand, rubric);
    let dims = rubric.dims();
    let score_lines = dims
        .iter()
        .map(|d| {
            let s = dim_score(&cand.scores, d);
            format!("- {}：{}（{}）", d.name, score_text(Some(s.score as f64)), s.note)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let user = format!(
        "面试已结束，请为候选人 **{}** 输出一份结构化中文 Markdown 面评纪要（不要用 ```markdown 包裹）。\n\n\
        【完整对话记录】\n{}\n\n\
        【原声对照 ASR 复核结果（请重点采信原声纠错与语气判断）】\n{}\n\n\
        {}\n\n【当前维度评分参考（加权均分 {}）】\n{}\n\n\
        请严格包含以下 6 个章节：\n\
        ## 1. 一句话结论与录用建议（含建议等级 S~C 与定位）\n\
        ## 2. 核心亮点（结合面试原话举证）\n\
        ## 3. 疑点 / 水分 / 风险核查结果\n\
        ## 4. 维度评分表（逐项列出上面的评分维度、权重、得分与依据）\n\
        ## 5. 若推进二面/发 Offer，需要进一步确认的关键事项\n\
        ## 6. 建议入职后前 30 天培养路径",
        cand.name,
        transcript,
        audio_review_block,
        render_dims(&dims),
        score_text(weighted_avg(&cand.scores, &dims)),
        score_lines
    );
    let reply = invoke_llm_traced(cfg, Some(&cfg.text_model), &sys, &user, None, 120).await?;
    Ok(FinalReport {
        report_md: reply.text,
        fallback_note: reply.fallback_note,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioReconstructResult {
    pub signals: Vec<RadarSignal>,
    pub utterances: Vec<crate::domain::Utterance>,
    pub fallback_note: String,
}

/// Track B：把完整归档录音按 chunk_sec 切片，按多面试官对 1 位候选人场景重听、重构清晰对话并输出校准雷达
pub async fn analyze_audio_file(
    cfg: &AppConfig,
    audio_path: &str,
    cand: &Candidate,
) -> Result<AudioReconstructResult, String> {
    ensure_audio_engine(cfg)?;
    let p = Path::new(audio_path);
    if !p.is_file() {
        return Err(format!("找不到录音文件：{audio_path}"));
    }

    let full_asr = if cand.utterances.is_empty() {
        "（暂无对应 ASR 文本）".to_string()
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

    // 若有 ffmpeg，按配置的 audio_chunk_sec 切片逐段复核；否则整段复核
    let mut chunk_files: Vec<std::path::PathBuf> = Vec::new();
    if let Some(ffmpeg) = find_binary("ffmpeg") {
        let out_dir = p.with_extension("relisten_slices");
        let _ = std::fs::create_dir_all(&out_dir);
        if let Ok(entries) = std::fs::read_dir(&out_dir) {
            for e in entries.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let pattern = out_dir.join("chunk_%03d.mp3");
        let ok = std::process::Command::new(ffmpeg)
            .args([
                "-y",
                "-loglevel",
                "error",
                "-i",
                &p.display().to_string(),
                "-f",
                "segment",
                "-segment_time",
                &cfg.audio_chunk_sec.max(30).to_string(),
                "-reset_timestamps",
                "1",
                "-c",
                "copy",
                &pattern.display().to_string(),
            ])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            if let Ok(entries) = std::fs::read_dir(&out_dir) {
                for e in entries.flatten() {
                    let ep = e.path();
                    if ep.extension().and_then(|s| s.to_str()) == Some("mp3")
                        && std::fs::metadata(&ep).map(|m| m.len()).unwrap_or(0) > 400
                    {
                        chunk_files.push(ep);
                    }
                }
            }
            chunk_files.sort();
        }
    }
    if chunk_files.is_empty() {
        chunk_files.push(p.to_path_buf());
    }

    let mut all_signals: Vec<RadarSignal> = Vec::new();
    let mut all_utterances: Vec<crate::domain::Utterance> = Vec::new();
    let mut fallback_note = String::new();
    let total = chunk_files.len();
    let chunk_sec = cfg.audio_chunk_sec.max(30) as usize;
    for (idx, cf) in chunk_files.iter().enumerate() {
        let start_s = idx * chunk_sec;
        let end_s = (idx + 1) * chunk_sec;
        let range = format!(
            "第 {}/{} 段 {:02}:{:02}–{:02}:{:02}",
            idx + 1,
            total,
            start_s / 60,
            start_s % 60,
            end_s / 60,
            end_s % 60
        );
        // agy 失败过一次后，剩余切片直接用千问，不再逐段等待 agy 超时
        let (rev, note) = review_audio_slice(
            cfg,
            &cf.display().to_string(),
            &cand.name,
            &range,
            &full_asr,
            !fallback_note.is_empty(),
        )
        .await?;
        if fallback_note.is_empty() {
            fallback_note = note;
        }
        all_signals.extend(rev.signals);
        for (ti, turn) in rev.cleaned_turns.into_iter().enumerate() {
            let ts = if !turn.ts_hint.trim().is_empty() {
                turn.ts_hint.trim().to_string()
            } else {
                let approx = start_s + ti * 8;
                format!("{:02}:{:02}", approx / 60, approx % 60)
            };
            let note = if turn.role == "interviewer" && !turn.speaker.trim().is_empty() {
                format!("原声重构 · {}", turn.speaker.trim())
            } else {
                "原声重构".to_string()
            };
            all_utterances.push(crate::domain::Utterance {
                id: format!("u-re-{idx}-{ti}-{}", &uuid::Uuid::new_v4().to_string()[..6]),
                role: turn.role,
                text: turn.text,
                ts,
                audio_note: Some(note),
            });
        }
    }
    Ok(AudioReconstructResult {
        signals: all_signals,
        utterances: all_utterances,
        fallback_note,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsrCorrectionItem {
    pub asr: String,
    pub actual: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanedTurn {
    pub role: String, // "interviewer" | "candidate"
    pub text: String,
    #[serde(default)]
    pub speaker: String, // e.g. "面试官1" / "王总" / "候选人"
    #[serde(default)]
    pub ts_hint: String, // e.g. "01:25"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioSliceReview {
    pub signals: Vec<RadarSignal>,
    pub corrections: Vec<AsrCorrectionItem>,
    pub cleaned_turns: Vec<CleanedTurn>,
}

/// 能听录音的只有 agy 与千问
fn ensure_audio_engine(cfg: &AppConfig) -> Result<(), String> {
    if cfg.analyzer_backend == "agy" || qwen::is_ready(cfg) {
        return Ok(());
    }
    Err("原声复核需要 agy 引擎，或在设置中开启千问兜底并填写百炼 API Key".to_string())
}

/// 将单个原声切片 MP3 与对应时间窗的 ASR 逐字稿一起送给大模型逐句对照复核，返回校准信号 + 词级纠错 + 清晰对话补录
pub async fn review_audio_slice_with_asr(
    cfg: &AppConfig,
    audio_path: &str,
    candidate_name: &str,
    time_range: &str,
    asr_window_text: &str,
) -> Result<AudioSliceReview, String> {
    review_audio_slice(cfg, audio_path, candidate_name, time_range, asr_window_text, false)
        .await
        .map(|(review, _)| review)
}

/// 返回复核结果与兜底说明（由 agy 完成时说明为空）
async fn review_audio_slice(
    cfg: &AppConfig,
    audio_path: &str,
    candidate_name: &str,
    time_range: &str,
    asr_window_text: &str,
    skip_agy: bool,
) -> Result<(AudioSliceReview, String), String> {
    ensure_audio_engine(cfg)?;
    let p = Path::new(audio_path);
    if !p.is_file() {
        return Err(format!("找不到录音切片：{audio_path}"));
    }
    let asr_excerpt: String = if asr_window_text.trim().is_empty() {
        "（该时段暂无对齐的 ASR 文本）".to_string()
    } else {
        asr_window_text.chars().take(6000).collect()
    };

    let interviewer_names: String = crate::voiceprint::list_summaries()
        .unwrap_or_default()
        .into_iter()
        .map(|v| v.label)
        .collect::<Vec<_>>()
        .join("、");
    let panel_hint = if interviewer_names.is_empty() {
        "现场通常是多位面试官（可标记为 面试官1 / 面试官2）面 1 位候选人".to_string()
    } else {
        format!("已登记面试官包括：{interviewer_names}（现场通常是多位面试官面 1 位候选人）")
    };

    let build_prompt = |source: &str| format!(
        "{}候选人 {} 的面试原声录音切片（{}）\n\n\
        【关键场景与智能角色判断要求】\n\
        - {}，候选人只有唯一 1 人（{}）。\n\
        - 请同时结合声音音色与语义上下文智能区分角色：凡是发问、追问项目细节、介绍公司/岗位/薪资/驻场要求、控场推进的均为 interviewer（可在 speaker 中区分 面试官1/面试官2 或对应姓名）；凡是自我介绍、回答个人项目与技术细节、表达个人意愿的均为唯一的 candidate。\n\
        - 务必把该段原声完整重构为结构清晰、标点自然、无碎句乱码的对话轮次 cleaned_turns，纠正所有 ASR 错别字与技术术语。\n\n\
        【同一时间段的实时 ASR 识别文本（供参考纠错，一切以真实原声为准）】\n{}\n\n\
        请输出 5 类结构化校准结果：\n\
        1. asr_corrections：ASR 误听/错别字/技术术语纠错（原 ASR 错误片段 → 原声实际内容）\n\
        2. cleaned_turns：按真实原声重构后的清晰对话轮次（role 只能是 \"interviewer\" 或 \"candidate\"，speaker 填如 \"面试官1\"/\"面试官2\" 或候选人名，ts_hint 填该句大致时间如 \"01:20\"；若该时段全是静音则输出空数组）\n\
        3. tone_signals：语气信号（自信流畅/明显犹豫/疑似照念/回避转折）\n\
        4. verified_facts：原声核实的关键事实\n\
        5. risk_flags：风险预警\n\n\
        严格只输出合法 JSON：\n\
        {{\n\
          \"audio_summary\": \"一句话总结该段原声复核结论\",\n\
          \"asr_corrections\": [{{\"asr\": \"原ASR误听词或短句\", \"actual\": \"实际原声\", \"note\": \"简述\"}}],\n\
          \"cleaned_turns\": [{{\"role\": \"interviewer|candidate\", \"speaker\": \"面试官1|面试官2|候选人\", \"ts_hint\": \"01:20\", \"text\": \"重构整理后的完整原话\"}}],\n\
          \"tone_signals\": [{{\"tag\": \"标签\", \"detail\": \"依据\"}}],\n\
          \"verified_facts\": [\"事实1\"],\n\
          \"risk_flags\": [\"风险1\"]\n\
        }}",
        source,
        candidate_name,
        time_range,
        panel_hint,
        candidate_name,
        asr_excerpt
    );
    let role = "你是专业面试原声复核员，负责把实时 ASR 逐字稿与真实录音对照校准，只输出合法 JSON。";
    let agy_result = if cfg.analyzer_backend != "agy" {
        Err("当前主引擎不支持听录音".to_string())
    } else if skip_agy {
        Err("agy 不可用".to_string())
    } else {
        let source = format!("请先调用 `read_file` 读取录音文件 {}，亲耳精听", p.display());
        invoke_llm(cfg, Some(&cfg.audio_model), role, &build_prompt(&source), p.parent(), 150)
            .await
            .and_then(|raw| extract_json_value(&raw))
    };
    let (val, fallback_note) = match agy_result {
        Ok(val) => (val, String::new()),
        Err(e) if qwen::is_ready(cfg) => {
            let prompt = format!("{role}\n\n{}", build_prompt("请亲耳精听附带的"));
            let val = qwen::listen(cfg, &prompt, p, 150)
                .await
                .and_then(|raw| extract_json_value(&raw))
                .map_err(|q| format!("{e}；千问兜底也失败：{q}"))?;
            (val, format!("已由千问完成（{e}）"))
        }
        Err(e) => return Err(e),
    };
    let mut out: Vec<RadarSignal> = Vec::new();
    let mut corrections: Vec<AsrCorrectionItem> = Vec::new();
    let mut cleaned_turns: Vec<CleanedTurn> = Vec::new();

    if let Some(arr) = val["asr_corrections"].as_array() {
        for item in arr {
            let asr = item["asr"].as_str().unwrap_or("").trim();
            let actual = item["actual"].as_str().unwrap_or("").trim();
            if !asr.is_empty() && !actual.is_empty() && asr != actual {
                corrections.push(AsrCorrectionItem {
                    asr: asr.to_string(),
                    actual: actual.to_string(),
                });
            }
            if !asr.is_empty() || !actual.is_empty() {
                out.push(RadarSignal {
                    kind: "warn".to_string(),
                    title: format!("ASR 纠错 ({time_range})"),
                    detail: format!("「{asr}」→「{actual}」{}", item["note"].as_str().map(|s| if s.is_empty() { String::new() } else { format!("（{s}）") }).unwrap_or_default()),
                    ..Default::default()
                });
            }
        }
    }
    if let Some(arr) = val["cleaned_turns"].as_array() {
        for item in arr {
            let text = item["text"].as_str().unwrap_or("").trim();
            if !text.is_empty() {
                let role = match item["role"].as_str().unwrap_or("candidate").trim() {
                    "interviewer" | "面试官" => "interviewer",
                    _ => "candidate",
                };
                cleaned_turns.push(CleanedTurn {
                    role: role.to_string(),
                    text: text.to_string(),
                    speaker: item["speaker"].as_str().unwrap_or("").trim().to_string(),
                    ts_hint: item["ts_hint"].as_str().unwrap_or("").trim().to_string(),
                });
            }
        }
    }
    if let Some(arr) = val["tone_signals"].as_array() {
        for item in arr {
            let tag = item["tag"].as_str().unwrap_or("语气").trim();
            let detail = item["detail"].as_str().unwrap_or("").trim();
            if !detail.is_empty() {
                out.push(RadarSignal {
                    kind: "ok".to_string(),
                    title: format!("语气 · {tag} ({time_range})"),
                    detail: detail.to_string(),
                    ..Default::default()
                });
            }
        }
    }
    if let Some(arr) = val["verified_facts"].as_array() {
        for item in arr {
            if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                out.push(RadarSignal {
                    kind: "ok".to_string(),
                    title: format!("原声核实 ({time_range})"),
                    detail: s.to_string(),
                    ..Default::default()
                });
            }
        }
    }
    if let Some(arr) = val["risk_flags"].as_array() {
        for item in arr {
            if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                out.push(RadarSignal {
                    kind: "danger".to_string(),
                    title: format!("风险预警 ({time_range})"),
                    detail: s.to_string(),
                    ..Default::default()
                });
            }
        }
    }
    if out.is_empty() {
        if let Some(sum) = val["audio_summary"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            out.push(RadarSignal {
                kind: "ok".to_string(),
                title: format!("原声复核 ({time_range})"),
                detail: sum.to_string(),
                ..Default::default()
            });
        }
    }
    let review = AudioSliceReview {
        signals: out,
        corrections,
        cleaned_turns,
    };
    Ok((review, fallback_note))
}

const DIMENSION_RULES: &str = "dimensions 是面试评分维度：4-6 个，权重合计 100，按岗位实际要求的重要性分配；只列 JD 真正要求且能在面试中考察的能力，JD 没有提到 AI 工具或 AI 提效时不要设置相关维度。";

/// 从粘贴的 JD 文本或导入的 PDF 岗位文件自动拆解结构化 Rubric
pub async fn parse_jd_to_rubric(
    cfg: &AppConfig,
    jd_text: &str,
    pdf_path: Option<&str>,
) -> Result<Rubric, String> {
    let trimmed = jd_text.trim();
    let pdf_opt = pdf_path
        .map(Path::new)
        .filter(|p| p.is_file());

    let (prompt, add_dir) = if let Some(p) =
        pdf_opt.filter(|_| trimmed.chars().count() < 40 && cfg.analyzer_backend == "agy")
    {
        (
            format!(
                "请先调用 `read_file` 阅读岗位需求 PDF：{}，提取岗位核心要求并转化为结构化面试标准（Rubric）。\n\n\
                只输出合法 JSON：\n\
                {{\"role_title\":\"岗位名称\",\"core_goal\":\"1-2句核心目标与培养定位\",\"key_traits\":\"性格、态度与软素质偏好\",\"pragmatic_bar\":\"务实录用门槛与可放宽点\",\"custom_questions\":[\"必问母题1\",\"必问母题2\",\"必问母题3\",\"必问母题4\",\"必问母题5\"],\"extra_notes\":\"薪资/出差/加分项等补充\",\"dimensions\":[{{\"name\":\"维度名(2-6字)\",\"weight\":30,\"criteria\":\"怎样算高分、怎样算低分(<=40字)\"}}]}}\n{DIMENSION_RULES}",
                p.display()
            ),
            p.parent(),
        )
    } else {
        if trimmed.is_empty() {
            return Err("请先粘贴岗位需求（JD）文本或导入岗位文件".to_string());
        }
        let excerpt: String = trimmed.chars().take(12000).collect();
        (
            format!(
                "请将以下岗位需求（JD）拆解为一份实战派结构化面试标准（Rubric），生成的通用母题要犀利、接地气、可直接拿来问候选人。\n\n【原始岗位需求】\n{}\n\n\
                只输出合法 JSON：\n\
                {{\"role_title\":\"岗位名称\",\"core_goal\":\"1-2句核心目标与培养定位\",\"key_traits\":\"性格、态度与软素质偏好\",\"pragmatic_bar\":\"务实录用门槛与可放宽点\",\"custom_questions\":[\"必问母题1\",\"必问母题2\",\"必问母题3\",\"必问母题4\",\"必问母题5\"],\"extra_notes\":\"薪资/出差/加分项等补充\",\"dimensions\":[{{\"name\":\"维度名(2-6字)\",\"weight\":30,\"criteria\":\"怎样算高分、怎样算低分(<=40字)\"}}]}}\n{DIMENSION_RULES}",
                excerpt
            ),
            None,
        )
    };

    let raw = invoke_llm(
        cfg,
        Some(&cfg.parse_model),
        "你是资深技术招聘负责人，擅长把岗位 JD 拆解为高信噪比的结构化面试标准，只输出合法 JSON。",
        &prompt,
        add_dir,
        90,
    )
    .await?;
    let val = extract_json_value(&raw)?;
    let def = Rubric::default();
    let qs = val["custom_questions"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .take(12)
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty())
        .unwrap_or(def.custom_questions);

    let dimensions = build_dimensions(
        val["dimensions"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|d| {
                        (
                            d["name"].as_str().unwrap_or("").to_string(),
                            d["weight"].as_f64(),
                            d["criteria"].as_str().unwrap_or("").to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default(),
    );

    Ok(Rubric {
        role_title: val["role_title"].as_str().unwrap_or(&def.role_title).trim().to_string(),
        core_goal: val["core_goal"].as_str().unwrap_or(&def.core_goal).trim().to_string(),
        key_traits: val["key_traits"].as_str().unwrap_or(&def.key_traits).trim().to_string(),
        pragmatic_bar: val["pragmatic_bar"].as_str().unwrap_or(&def.pragmatic_bar).trim().to_string(),
        custom_questions: qs,
        extra_notes: val["extra_notes"].as_str().unwrap_or("").trim().to_string(),
        dimensions: if dimensions.is_empty() { default_dimensions() } else { dimensions },
    })
}

/// 检测 agy CLI 登录态（agy login --status）
pub async fn check_agy_auth(cfg: &AppConfig) -> Result<String, String> {
    let bin = resolve_bin(cfg, "agy")?;
    let args = vec!["login".to_string(), "--status".to_string()];
    match run_command_with_timeout(&bin, &args, 12).await {
        Ok(out) => {
            let first = out.lines().find(|l| !l.trim().is_empty()).unwrap_or("已登录");
            Ok(first.trim().to_string())
        }
        Err(e) => Err(format!("agy 未登录或检测失败：{e}")),
    }
}

/// 设置页一键连通性探针
pub async fn test_engine(cfg: &AppConfig) -> Result<String, String> {
    let start = Instant::now();
    let reply = invoke_llm_traced(
        cfg,
        Some(&cfg.text_model),
        "Reply strictly with: {\"ok\": true}",
        "ping",
        None,
        35,
    )
    .await?;
    let ms = start.elapsed().as_millis();
    let preview: String = reply.text.trim().chars().take(80).collect();
    let result = format!(
        "连接成功（{} · {} · {}ms）回复：{}",
        reply.engine, reply.model, ms, preview
    );
    Ok(if reply.fallback_note.is_empty() {
        result
    } else {
        format!("{}。{result}", reply.fallback_note)
    })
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

    #[test]
    fn scores_follow_position_dimensions() {
        let dims = build_dimensions(vec![
            ("客户沟通".to_string(), Some(70.0), "能讲清真实案例".to_string()),
            ("抗压吃苦".to_string(), Some(30.0), String::new()),
        ]);
        let prompt = render_dims(&dims);
        assert!(prompt.contains("客户沟通（权重 70%"));
        assert!(!prompt.contains("AI 提效"));
        assert!(!scores_template(&dims, "x").contains("ai_leverage"));

        let current = Scores::from([("grit".to_string(), DimensionScore { score: 7.0, note: "旧依据".to_string() })]);
        // 模型用名称作键也能读到；没聊到的维度保留基准分；多余的维度忽略
        let v = json!({
            "客户沟通": {"score": 8, "note": "案例具体"},
            "grit": {"score": 0, "note": "未考察"},
            "ai_leverage": {"score": 2, "note": "不该出现"}
        });
        let out = read_scores(&v, &dims, &current);
        assert_eq!(out.len(), 2);
        assert_eq!(out[&dims[0].key].score, 8.0);
        assert_eq!(out["grit"].score, 7.0);
        assert_eq!(out["grit"].note, "旧依据");
    }
}

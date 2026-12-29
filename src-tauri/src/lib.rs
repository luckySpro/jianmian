mod asr;
mod cli_detect;
mod config;
mod doc_text;
mod domain;
mod engine;
mod export;
mod jj_client;
mod models;
mod qwen;
mod speaker_embed;
mod storage;
mod system_audio;
mod update;
mod voiceprint;

use asr::AsrManager;
use base64::Engine as _;
use cli_detect::CliToolStatus;
use config::AppConfig;
use domain::{Candidate, JjDimScore, Position, RadarSignal, Rubric, ScoreTrail, VetoCheck};
use engine::{AnalysisResult, ParsedResumeMeta};
use jj_client::{JjLibraryAskResult, JjLibrarySummary, JjMeInfo};
use serde::Serialize;
use std::fs;
use system_audio::{Signal, SystemAudio};
use tauri::{Emitter, LogicalSize, Manager, Size, State};
use update::{PendingUpdate, UpdateInfo};
use voiceprint::VoiceprintSummary;

#[tauri::command]
fn cmd_detect_local_clis() -> Vec<CliToolStatus> {
    cli_detect::detect_local_clis()
}

#[tauri::command]
async fn cmd_list_models(cfg: AppConfig) -> Result<models::ModelList, String> {
    models::list_models(&cfg).await
}

#[tauri::command]
fn cmd_load_config() -> Result<AppConfig, String> {
    config::load_config()
}

#[tauri::command]
fn cmd_save_config(cfg: AppConfig) -> Result<AppConfig, String> {
    config::save_config(cfg)
}

#[tauri::command]
fn cmd_reset_config() -> Result<AppConfig, String> {
    config::reset_config()
}

/// 取走启动时的数据恢复提示（损坏文件恢复/隔离）
#[tauri::command]
fn cmd_take_storage_notices() -> Vec<String> {
    storage::take_notices()
}

#[tauri::command]
fn cmd_load_positions() -> Result<Vec<Position>, String> {
    domain::load_positions()
}

#[tauri::command]
fn cmd_save_positions(positions: Vec<Position>) -> Result<(), String> {
    domain::save_positions(&positions)
}

#[tauri::command]
fn cmd_create_position(title: Option<String>, rubric: Option<Rubric>) -> Result<Position, String> {
    domain::create_position(title.as_deref(), rubric)
}

#[tauri::command]
fn cmd_create_candidate_in_position(
    position_id: String,
    name: String,
    age: String,
    slot: String,
    mode_hint: String,
) -> Result<Candidate, String> {
    domain::create_candidate_in_position(&position_id, &name, &age, &slot, &mode_hint)
}

#[tauri::command]
fn cmd_import_resume_pdf_to_position(
    position_id: String,
    file_path: String,
) -> Result<Candidate, String> {
    domain::import_resume_pdf_to_position(&position_id, &file_path)
}

#[tauri::command]
fn cmd_import_resumes_batch(
    position_id: String,
    file_paths: Vec<String>,
) -> Result<domain::ImportBatchResult, String> {
    domain::import_resumes_batch(&position_id, &file_paths)
}

#[tauri::command]
fn cmd_import_audio_for_candidate(
    position_id: String,
    candidate_id: String,
    file_path: String,
) -> Result<String, String> {
    domain::import_audio_for_candidate(&position_id, &candidate_id, &file_path)
}

#[tauri::command]
fn cmd_replace_candidate_pdf(
    position_id: String,
    candidate_id: String,
    file_path: String,
) -> Result<Candidate, String> {
    domain::replace_candidate_pdf(&position_id, &candidate_id, &file_path)
}

#[tauri::command]
fn cmd_open_file_in_os(file_path: String) -> Result<(), String> {
    let p = std::path::Path::new(&file_path);
    if !p.is_file() {
        return Err("原始文件不存在或已被移动".to_string());
    }
    open_in_os(&file_path)
}

/// 用系统默认程序打开文件或网址
fn open_in_os(target: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open").arg(target).status();
    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("cmd")
        .args(["/C", "start", "", target])
        .status();
    #[cfg(all(unix, not(target_os = "macos")))]
    let status = std::process::Command::new("xdg-open").arg(target).status();

    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("系统打开失败（exit {:?}）", s.code())),
        Err(e) => Err(format!("无法调用系统默认程序：{e}")),
    }
}

#[tauri::command]
fn cmd_export_candidate_file(
    candidate: Candidate,
    rubric: Rubric,
    format: String,
    out_path: String,
) -> Result<(), String> {
    export::export_candidate_file(&candidate, &rubric, &format, &out_path)
}

#[tauri::command]
fn cmd_export_position_file(
    position: Position,
    format: String,
    out_path: String,
) -> Result<(), String> {
    export::export_position_file(&position, &format, &out_path)
}

#[tauri::command]
fn cmd_export_position_results(
    position: Position,
    round: String,
    format: String,
    out_path: String,
) -> Result<(), String> {
    export::export_position_results(&position, &round, &format, &out_path)
}

#[tauri::command]
fn cmd_load_rubric() -> Result<Rubric, String> {
    domain::load_rubric()
}

#[tauri::command]
fn cmd_save_rubric(rubric: Rubric) -> Result<Rubric, String> {
    domain::save_rubric(rubric)
}

#[tauri::command]
fn cmd_load_candidates() -> Result<Vec<Candidate>, String> {
    domain::load_candidates()
}

#[tauri::command]
fn cmd_save_candidates(candidates: Vec<Candidate>) -> Result<(), String> {
    domain::save_candidates(&candidates)
}

#[tauri::command]
fn cmd_create_candidate(
    name: String,
    age: String,
    slot: String,
    mode_hint: String,
) -> Result<Candidate, String> {
    domain::create_candidate(&name, &age, &slot, &mode_hint)
}

#[tauri::command]
fn cmd_import_resume_pdf(file_path: String) -> Result<Candidate, String> {
    domain::import_resume_pdf(&file_path)
}

#[tauri::command]
fn cmd_read_jd_file(file_path: String) -> Result<String, String> {
    domain::read_jd_file(&file_path)
}

#[tauri::command]
fn cmd_export_markdown(candidate: Candidate, rubric: Rubric) -> String {
    domain::export_candidate_markdown(&candidate, &rubric)
}

#[tauri::command]
fn cmd_export_leaderboard(candidates: Vec<Candidate>, rubric: Rubric) -> String {
    domain::export_leaderboard_markdown(&candidates, &rubric)
}

#[tauri::command]
fn cmd_write_text_file(file_path: String, content: String) -> Result<(), String> {
    let p = std::path::Path::new(&file_path);
    let tmp = p.with_extension("tmp");
    fs::write(&tmp, content.as_bytes()).map_err(|e| format!("写入文件失败: {e}"))?;
    fs::rename(&tmp, p).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("保存文件失败: {e}")
    })
}

#[tauri::command]
async fn cmd_check_update(
    app: tauri::AppHandle,
    pending: State<'_, PendingUpdate>,
) -> Result<Option<UpdateInfo>, String> {
    update::check(&app, &pending).await
}

/// 下载安装更新并重启；收听中不允许，避免中断录音
#[tauri::command]
async fn cmd_install_update(
    app: tauri::AppHandle,
    pending: State<'_, PendingUpdate>,
    asr: State<'_, AsrManager>,
) -> Result<(), String> {
    if asr.is_running().await {
        return Err("正在收听，请先停止收听再升级".to_string());
    }
    update::install(&app, &pending).await?;
    app.restart()
}

#[tauri::command]
fn cmd_open_releases_page() -> Result<(), String> {
    open_in_os("https://github.com/luckySpro/jianmian/releases/latest")
}

#[derive(Debug, Clone, Serialize)]
struct JjJdParseResult {
    rubric: Rubric,
    veto_rules: Vec<String>,
    jj_profile_json: serde_json::Value,
    profile_md: String,
}

#[derive(Debug, Clone, Serialize)]
struct JjResumeMatchResult {
    score: f64,
    verdict: String,
    summary: String,
    signals: Vec<RadarSignal>,
    dim_scores: Vec<JjDimScore>,
    jj_assessment_json: serde_json::Value,
}

#[derive(Debug, Clone, Serialize)]
struct JjInterviewAssessResult {
    trail: ScoreTrail,
    dim_scores: Vec<JjDimScore>,
    report_md: String,
}

fn extract_jj_dim_scores(result: &serde_json::Value) -> Vec<JjDimScore> {
    let mut out = Vec::new();
    let arr = result["dimensions"]
        .as_array()
        .or_else(|| result["competencies"].as_array())
        .or_else(|| result["items"].as_array());
    if let Some(items) = arr {
        for it in items {
            let name = it["name"]
                .as_str()
                .or_else(|| it["dimension"].as_str())
                .or_else(|| it["code"].as_str())
                .unwrap_or("")
                .trim();
            if name.is_empty() {
                continue;
            }
            if let Some(sc) = it["score"].as_f64().or_else(|| it["weighted_score"].as_f64()) {
                let note = it["evidence"]
                    .as_str()
                    .or_else(|| it["reason"].as_str())
                    .or_else(|| it["note"].as_str())
                    .or_else(|| it["level"].as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                out.push(JjDimScore {
                    name: name.to_string(),
                    score: sc,
                    note,
                });
            }
        }
    }
    out
}

#[tauri::command]
async fn cmd_jj_check_connection(cfg: AppConfig) -> Result<JjMeInfo, String> {
    jj_client::check_connection(&cfg).await
}

#[tauri::command]
async fn cmd_jj_jd_parse(
    cfg: AppConfig,
    title: String,
    jd_text: String,
) -> Result<JjJdParseResult, String> {
    let data = jj_client::jd_parse(&cfg, &title, &jd_text).await?;
    let prof = data.get("profile").cloned().unwrap_or(data.clone());
    let profile_md = data["profile_md"].as_str().unwrap_or("").to_string();

    let mut veto_rules = Vec::new();
    let mut comp_names = Vec::new();
    let mut comp_dims = Vec::new();
    if let Some(arr) = prof["competencies"].as_array() {
        for c in arr {
            let name = c["name"].as_str().unwrap_or("").trim();
            if name.is_empty() {
                continue;
            }
            if c["veto"].as_bool().unwrap_or(false) {
                veto_rules.push(name.to_string());
            } else {
                comp_names.push(name.to_string());
                let criteria = c["description"].as_str().unwrap_or("").to_string();
                comp_dims.push((name.to_string(), c["weight"].as_f64(), criteria));
            }
        }
    }
    let must_have: Vec<String> = prof["must_have"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();

    let role_title = prof["title"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&title)
        .to_string();
    let summary = prof["summary"].as_str().unwrap_or("").to_string();
    let mut def = Rubric {
        role_title,
        ..Rubric::default()
    };
    if !summary.is_empty() {
        def.core_goal = summary;
    }
    let dims = domain::build_dimensions(comp_dims);
    if !dims.is_empty() {
        def.dimensions = dims;
    }
    if !comp_names.is_empty() {
        def.key_traits = format!("核心胜任力：{}", comp_names.join("、"));
    }
    if !must_have.is_empty() {
        def.pragmatic_bar = format!("必备要求：{}", must_have.join("；"));
    }

    Ok(JjJdParseResult {
        rubric: def,
        veto_rules,
        jj_profile_json: prof,
        profile_md,
    })
}

#[tauri::command]
async fn cmd_jj_jd_optimize(
    cfg: AppConfig,
    title: String,
    jd_text: String,
) -> Result<String, String> {
    let data = jj_client::jd_optimize(&cfg, &title, &jd_text).await?;
    data["jd"]
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "jj-core 未返回优化后的 JD 文本".to_string())
}

#[tauri::command]
async fn cmd_jj_resume_match(
    cfg: AppConfig,
    position: Position,
    candidate: Candidate,
) -> Result<JjResumeMatchResult, String> {
    let prof = position
        .jj_profile_json
        .ok_or_else(|| "当前岗位尚未通过 jj-core 解析生成岗位画像，请先在「岗位列表 / JD」点击拆解".to_string())?;
    let data = jj_client::resume_match(&cfg, &prof, &candidate.resume_text).await?;
    let result = data.get("result").cloned().unwrap_or(data.clone());
    let score = result["score"]
        .as_f64()
        .or_else(|| result["total_score"].as_f64())
        .unwrap_or(60.0);
    let verdict = result["level"]
        .as_str()
        .or_else(|| result["recommendation"].as_str())
        .unwrap_or("已初筛")
        .to_string();
    let summary = result["summary"].as_str().unwrap_or("").to_string();

    let mut signals = Vec::new();
    if let Some(arr) = result["suspicions"].as_array() {
        for s in arr {
            let text = s
                .as_str()
                .map(|x| x.to_string())
                .or_else(|| s["detail"].as_str().map(|x| x.to_string()))
                .or_else(|| s["title"].as_str().map(|x| x.to_string()))
                .unwrap_or_default();
            if !text.is_empty() {
                signals.push(RadarSignal {
                    kind: "warn".to_string(),
                    title: "jj-core 初筛疑点".to_string(),
                    detail: text,
                    ..Default::default()
                });
            }
        }
    }
    let dim_scores = extract_jj_dim_scores(&result);
    Ok(JjResumeMatchResult {
        score,
        verdict,
        summary,
        signals,
        dim_scores,
        jj_assessment_json: result,
    })
}

#[tauri::command]
async fn cmd_jj_interview_assess(
    cfg: AppConfig,
    position: Position,
    candidate: Candidate,
) -> Result<JjInterviewAssessResult, String> {
    let prof = position
        .jj_profile_json
        .ok_or_else(|| "当前岗位缺少 jj-core 岗位画像，请先在「岗位列表 / JD」通过 jj-core 解析".to_string())?;
    let mut notes = String::new();
    for u in &candidate.utterances {
        let role = if u.role == "interviewer" { "面试官" } else { &candidate.name };
        notes.push_str(&format!("[{}] {}: {}\n", u.ts, role, u.text));
    }
    if !candidate.signals.is_empty() {
        notes.push_str("\n【原声对照复核与核验信号】\n");
        for s in &candidate.signals {
            notes.push_str(&format!("{}\n", s.to_line()));
        }
    }
    if !candidate.veto_checks.is_empty() {
        notes.push_str("\n【红线必核项核验结果】\n");
        for v in &candidate.veto_checks {
            notes.push_str(&format!("- {}：{}（{}）\n", v.name, v.status, v.note));
        }
    }

    let data = jj_client::interview_assess(
        &cfg,
        &candidate.name,
        &prof,
        candidate.jj_assessment_json.as_ref(),
        &notes,
    )
    .await?;

    let cleared: Vec<String> = data["cleared"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    x.as_str()
                        .map(|s| s.to_string())
                        .or_else(|| x["item"].as_str().map(|s| s.to_string()))
                        .or_else(|| x["reason"].as_str().map(|s| s.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let new_checks: Vec<String> = data["new_checks"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();

    let trail = ScoreTrail {
        from_score: data["from_score"].as_f64().unwrap_or(0.0),
        to_score: data["to_score"].as_f64().unwrap_or(0.0),
        decision: data["decision_name"]
            .as_str()
            .or_else(|| data["decision"].as_str())
            .unwrap_or("已重算")
            .to_string(),
        decision_reason: data["decision_reason"].as_str().unwrap_or("").to_string(),
        cleared,
        new_checks,
    };
    let report_md = data["report_md"]
        .as_str()
        .or_else(|| data["summary"].as_str())
        .unwrap_or("")
        .to_string();

    let dim_scores = extract_jj_dim_scores(&data["result"]);
    Ok(JjInterviewAssessResult {
        trail,
        dim_scores,
        report_md,
    })
}

#[tauri::command]
async fn cmd_jj_list_libraries(cfg: AppConfig) -> Result<Vec<JjLibrarySummary>, String> {
    jj_client::list_libraries(&cfg).await
}

#[tauri::command]
async fn cmd_jj_ask_library(
    cfg: AppConfig,
    code: String,
    question: String,
) -> Result<JjLibraryAskResult, String> {
    jj_client::ask_library(&cfg, &code, &question).await
}

#[tauri::command]
fn cmd_sync_veto_checks(position: Position, mut candidate: Candidate) -> Candidate {
    for rule in &position.veto_rules {
        if !candidate.veto_checks.iter().any(|v| &v.name == rule) {
            candidate.veto_checks.push(VetoCheck {
                name: rule.clone(),
                status: "pending".to_string(),
                note: String::new(),
            });
        }
    }
    candidate
}

#[tauri::command]
async fn cmd_test_engine(cfg: AppConfig) -> Result<String, String> {
    engine::test_engine(&cfg).await
}

#[tauri::command]
async fn cmd_analyze_live(
    cfg: AppConfig,
    candidate: Candidate,
    rubric: Rubric,
    elapsed_sec: Option<u32>,
) -> Result<AnalysisResult, String> {
    engine::analyze_live(&cfg, &candidate, &rubric, elapsed_sec.unwrap_or(0)).await
}

#[tauri::command]
async fn cmd_parse_resume_ai(
    cfg: AppConfig,
    candidate: Candidate,
    rubric: Rubric,
) -> Result<ParsedResumeMeta, String> {
    engine::parse_resume_ai(&cfg, &candidate, &rubric).await
}

#[tauri::command]
async fn cmd_generate_final_report(
    cfg: AppConfig,
    candidate: Candidate,
    rubric: Rubric,
) -> Result<engine::FinalReport, String> {
    engine::generate_final_report(&cfg, &candidate, &rubric).await
}

#[tauri::command]
async fn cmd_analyze_audio_file(
    cfg: AppConfig,
    audio_path: String,
    candidate: Candidate,
) -> Result<engine::AudioReconstructResult, String> {
    engine::analyze_audio_file(&cfg, &audio_path, &candidate).await
}

#[tauri::command]
fn cmd_vp_list() -> Result<Vec<VoiceprintSummary>, String> {
    voiceprint::list_summaries()
}

#[tauri::command]
fn cmd_vp_enroll(label: String, pcm_base64: String) -> Result<VoiceprintSummary, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(pcm_base64)
        .map_err(|e| format!("解码声纹录音失败: {e}"))?;
    voiceprint::enroll_from_pcm(&label, &bytes)
}

#[tauri::command]
fn cmd_vp_clear() -> Result<(), String> {
    voiceprint::clear_profiles()
}

#[tauri::command]
fn cmd_vp_delete(id: String) -> Result<Vec<VoiceprintSummary>, String> {
    voiceprint::delete_profile(&id)
}

#[tauri::command]
fn cmd_vp_rename(id: String, label: String) -> Result<Vec<VoiceprintSummary>, String> {
    voiceprint::rename_profile(&id, &label)
}

#[tauri::command]
async fn cmd_test_asr(cfg: AppConfig) -> Result<String, String> {
    asr::test_asr_connection(&cfg).await
}

#[tauri::command]
async fn cmd_parse_jd_to_rubric(
    cfg: AppConfig,
    jd_text: String,
    pdf_path: Option<String>,
) -> Result<Rubric, String> {
    engine::parse_jd_to_rubric(&cfg, &jd_text, pdf_path.as_deref()).await
}

#[tauri::command]
async fn cmd_check_agy_auth(cfg: AppConfig) -> Result<String, String> {
    engine::check_agy_auth(&cfg).await
}

#[tauri::command]
async fn cmd_asr_start(
    app: tauri::AppHandle,
    state: State<'_, AsrManager>,
    system_audio: State<'_, SystemAudio>,
    cfg: AppConfig,
    candidate_id: String,
    candidate_name: String,
    mode: String,
) -> Result<(), String> {
    system_audio.stop();
    // macOS 的 WebView 不支持共享窗口音频，「自动」由后端直接采集系统声音
    if cfg!(target_os = "macos") && mode == "dual" && cfg.uses_auto_candidate_channel() {
        let (pcm_app, signal_app) = (app.clone(), app.clone());
        system_audio
            .start(
                move |pcm| {
                    let asr = pcm_app.state::<AsrManager>();
                    let _ = tauri::async_runtime::block_on(asr.push_pcm(&pcm_app, "candidate", pcm));
                },
                move |signal| {
                    let _ = signal_app.emit("system-audio-silent", signal == Signal::Silent);
                },
            )
            .await?;
    }
    let started = state
        .start_mode(app, &cfg, &candidate_id, &candidate_name, &mode)
        .await;
    if started.is_err() {
        system_audio.stop();
    }
    started
}

#[tauri::command]
async fn cmd_asr_push_audio(
    app: tauri::AppHandle,
    state: State<'_, AsrManager>,
    channel: String,
    pcm_base64: String,
) -> Result<(), String> {
    state.push_pcm_base64(&app, &channel, &pcm_base64).await
}

#[tauri::command]
async fn cmd_asr_stop(
    app: tauri::AppHandle,
    state: State<'_, AsrManager>,
    system_audio: State<'_, SystemAudio>,
) -> Result<Option<String>, String> {
    system_audio.stop();
    state.stop_all(app).await
}

/// 一键切换「完整工作台」与「伴随浮窗（HUD）」模式
#[tauri::command]
fn cmd_set_hud_mode(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        win.set_always_on_top(enabled)
            .map_err(|e| format!("设置窗口置顶失败: {e}"))?;
        if enabled {
            win.set_size(Size::Logical(LogicalSize {
                width: 390.0,
                height: 700.0,
            }))
            .map_err(|e| format!("切换浮窗尺寸失败: {e}"))?;
        } else {
            win.set_size(Size::Logical(LogicalSize {
                width: 1240.0,
                height: 800.0,
            }))
            .map_err(|e| format!("恢复工作台尺寸失败: {e}"))?;
        }
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AsrManager::default())
        .manage(SystemAudio::default())
        .manage(PendingUpdate::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            cmd_detect_local_clis,
            cmd_list_models,
            cmd_load_config,
            cmd_save_config,
            cmd_reset_config,
            cmd_take_storage_notices,
            cmd_load_positions,
            cmd_save_positions,
            cmd_create_position,
            cmd_create_candidate_in_position,
            cmd_import_resume_pdf_to_position,
            cmd_import_resumes_batch,
            cmd_import_audio_for_candidate,
            cmd_replace_candidate_pdf,
            cmd_open_file_in_os,
            cmd_export_candidate_file,
            cmd_export_position_file,
            cmd_export_position_results,
            cmd_load_rubric,
            cmd_save_rubric,
            cmd_load_candidates,
            cmd_save_candidates,
            cmd_create_candidate,
            cmd_import_resume_pdf,
            cmd_read_jd_file,
            cmd_export_markdown,
            cmd_export_leaderboard,
            cmd_write_text_file,
            cmd_check_update,
            cmd_install_update,
            cmd_open_releases_page,
            cmd_jj_check_connection,
            cmd_jj_jd_parse,
            cmd_jj_jd_optimize,
            cmd_jj_resume_match,
            cmd_jj_interview_assess,
            cmd_jj_list_libraries,
            cmd_jj_ask_library,
            cmd_sync_veto_checks,
            cmd_test_engine,
            cmd_check_agy_auth,
            cmd_parse_jd_to_rubric,
            cmd_analyze_live,
            cmd_parse_resume_ai,
            cmd_generate_final_report,
            cmd_analyze_audio_file,
            cmd_vp_list,
            cmd_vp_enroll,
            cmd_vp_delete,
            cmd_vp_rename,
            cmd_vp_clear,
            cmd_test_asr,
            cmd_asr_start,
            cmd_asr_push_audio,
            cmd_asr_stop,
            cmd_set_hud_mode,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

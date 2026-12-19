mod asr;
mod cli_detect;
mod config;
mod domain;
mod engine;
mod export;
mod storage;
mod update;
mod voiceprint;

use asr::AsrManager;
use base64::Engine as _;
use cli_detect::CliToolStatus;
use config::AppConfig;
use domain::{Candidate, Position, RadarSignal, Rubric};
use engine::{AnalysisResult, ParsedResumeMeta};
use std::fs;
use tauri::{LogicalSize, Manager, Size, State};
use update::{UpdatePolicy, UpdateState};
use voiceprint::VoiceprintSummary;

#[tauri::command]
fn cmd_detect_local_clis() -> Vec<CliToolStatus> {
    cli_detect::detect_local_clis()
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
) -> Result<Vec<Candidate>, String> {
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
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open").arg(p).status();
    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("cmd")
        .args(["/C", "start", "", &file_path])
        .status();
    #[cfg(all(unix, not(target_os = "macos")))]
    let status = std::process::Command::new("xdg-open").arg(p).status();

    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("系统打开文件失败（exit {:?}）", s.code())),
        Err(e) => Err(format!("无法调用系统阅读器：{e}")),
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
fn cmd_export_markdown(candidate: Candidate) -> String {
    domain::export_candidate_markdown(&candidate)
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
fn cmd_check_update_policy(policy: UpdatePolicy) -> UpdateState {
    update::evaluate_update(env!("CARGO_PKG_VERSION"), &policy)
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
) -> Result<String, String> {
    engine::generate_final_report(&cfg, &candidate, &rubric).await
}

#[tauri::command]
async fn cmd_analyze_audio_file(
    cfg: AppConfig,
    audio_path: String,
    candidate: Candidate,
) -> Result<Vec<RadarSignal>, String> {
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
    cfg: AppConfig,
    candidate_id: String,
    candidate_name: String,
    mode: String,
) -> Result<(), String> {
    state
        .start_mode(app, &cfg, &candidate_id, &candidate_name, &mode)
        .await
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
) -> Result<Option<String>, String> {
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
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            cmd_detect_local_clis,
            cmd_load_config,
            cmd_save_config,
            cmd_reset_config,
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
            cmd_check_update_policy,
            cmd_test_engine,
            cmd_check_agy_auth,
            cmd_parse_jd_to_rubric,
            cmd_analyze_live,
            cmd_parse_resume_ai,
            cmd_generate_final_report,
            cmd_analyze_audio_file,
            cmd_vp_list,
            cmd_vp_enroll,
            cmd_vp_clear,
            cmd_asr_start,
            cmd_asr_push_audio,
            cmd_asr_stop,
            cmd_set_hud_mode,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

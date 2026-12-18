mod cli_detect;
mod config;
mod domain;
mod storage;
mod update;

use cli_detect::CliToolStatus;
use config::AppConfig;
use domain::{Candidate, Rubric};
use tauri::{LogicalSize, Manager, Size};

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
fn cmd_import_resume_pdf(file_path: String) -> Result<Candidate, String> {
    domain::import_resume_pdf(&file_path)
}

#[tauri::command]
fn cmd_export_markdown(candidate: Candidate) -> String {
    domain::export_candidate_markdown(&candidate)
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
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            cmd_detect_local_clis,
            cmd_load_config,
            cmd_save_config,
            cmd_reset_config,
            cmd_load_rubric,
            cmd_save_rubric,
            cmd_load_candidates,
            cmd_save_candidates,
            cmd_import_resume_pdf,
            cmd_export_markdown,
            cmd_set_hud_mode,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

use serde::{Deserialize, Serialize};
use std::env;
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliToolStatus {
    pub id: String,
    pub name: String,
    pub category: String, // "ai_cli" | "media_tool"
    pub available: bool,
    pub path: String,
    pub version: String,
    pub note: String,
}

/// 桌面 App 启动时拿不到完整 shell PATH，主动补全常见开发/用户目录
pub fn enriched_path_dirs() -> Vec<PathBuf> {
    let mut dirs_out: Vec<PathBuf> = Vec::new();
    if let Some(path_var) = env::var_os("PATH") {
        dirs_out.extend(env::split_paths(&path_var));
    }
    let extra_static = [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/Applications/ServBay/package/node/current/bin",
        "/Applications/ServBay/bin",
        "/usr/bin",
        "/bin",
    ];
    for p in extra_static {
        let pb = PathBuf::from(p);
        if !dirs_out.contains(&pb) {
            dirs_out.push(pb);
        }
    }
    if let Some(home) = dirs::home_dir() {
        let user_bins = [
            home.join(".local/bin"),
            home.join(".gemini/bin"),
            home.join(".cargo/bin"),
            home.join(".npm-global/bin"),
            home.join(".volta/bin"),
            home.join(".nvm/current/bin"),
            home.join("bin"),
        ];
        for pb in user_bins {
            if pb.is_dir() && !dirs_out.contains(&pb) {
                dirs_out.push(pb);
            }
        }
    }
    dirs_out
}

pub fn find_binary(bin_name: &str) -> Option<PathBuf> {
    let candidate = PathBuf::from(bin_name);
    if candidate.is_absolute() && candidate.is_file() {
        return Some(candidate);
    }
    for dir in enriched_path_dirs() {
        let full = dir.join(bin_name);
        if full.is_file() {
            return Some(full);
        }
        #[cfg(target_os = "windows")]
        {
            for ext in ["exe", "cmd", "bat"] {
                let with_ext = dir.join(format!("{bin_name}.{ext}"));
                if with_ext.is_file() {
                    return Some(with_ext);
                }
            }
        }
    }
    None
}

fn probe_version(path: &PathBuf, args: &[&str]) -> String {
    let out = Command::new(path).args(args).output();
    match out {
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout);
            let stderr = String::from_utf8_lossy(&o.stderr);
            let combined = if !stdout.trim().is_empty() {
                stdout.to_string()
            } else {
                stderr.to_string()
            };
            combined
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim()
                .chars()
                .take(80)
                .collect()
        }
        Err(_) => String::new(),
    }
}

/// 一次性检测本机支持的 AI CLI 与音视频/PDF 依赖工具
pub fn detect_local_clis() -> Vec<CliToolStatus> {
    let specs = [
        ("agy", "Antigravity CLI (agy)", "ai_cli", "agy", vec!["--version"], "双通道文字+原声精听首选"),
        ("claude", "Claude Code CLI", "ai_cli", "claude", vec!["--version"], "支持作为文字分析/简历解析引擎"),
        ("codex", "OpenAI Codex CLI", "ai_cli", "codex", vec!["--version"], "支持作为代码与架构深度追问引擎"),
        ("gemini", "Gemini CLI", "ai_cli", "gemini", vec!["--version"], "支持 Google Gemini 模型调用"),
        ("ollama", "Ollama 本地模型", "ai_cli", "ollama", vec!["--version"], "支持完全离线本地大模型分析"),
        ("ffmpeg", "FFmpeg 音频引擎", "media_tool", "ffmpeg", vec!["-version"], "用于 90s 原声切片与 MP3 归档"),
        ("pdftotext", "Poppler pdftotext", "media_tool", "pdftotext", vec!["-v"], "用于快速提取 PDF 简历文本层"),
    ];

    specs
        .into_iter()
        .map(|(id, name, category, bin, ver_args, note)| {
            if let Some(found) = find_binary(bin) {
                let version = probe_version(&found, &ver_args);
                CliToolStatus {
                    id: id.to_string(),
                    name: name.to_string(),
                    category: category.to_string(),
                    available: true,
                    path: found.display().to_string(),
                    version: if version.is_empty() {
                        "已检测到可执行文件".to_string()
                    } else {
                        version
                    },
                    note: note.to_string(),
                }
            } else {
                CliToolStatus {
                    id: id.to_string(),
                    name: name.to_string(),
                    category: category.to_string(),
                    available: false,
                    path: String::new(),
                    version: String::new(),
                    note: format!("未在系统 PATH 中找到 `{bin}`，{note}"),
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enriched_path_is_not_empty() {
        assert!(!enriched_path_dirs().is_empty());
    }

    #[test]
    fn detect_returns_all_expected_tools() {
        let list = detect_local_clis();
        assert_eq!(list.len(), 7);
        assert!(list.iter().any(|t| t.id == "agy"));
        assert!(list.iter().any(|t| t.id == "claude"));
        assert!(list.iter().any(|t| t.id == "codex"));
    }
}

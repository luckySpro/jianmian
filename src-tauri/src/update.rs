use semver::Version;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::{Update, UpdaterExt};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum UpdateState {
    UpToDate,
    Optional,
    Required,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdatePolicy {
    pub version: String,
    pub minimum: String,
    pub notes: String,
}

/// 遵循 lucky-rust-fullstack 附录 E 强制升级判定逻辑：
/// - `minimum > version` 视为无效策略，返回 Unknown（绝不误触强制）
/// - `current < minimum` → Required（不可关闭弹窗）
/// - `current < version` → Optional
pub fn evaluate_update(current_ver: &str, policy: &UpdatePolicy) -> UpdateState {
    let Ok(cur) = Version::parse(current_ver) else {
        return UpdateState::Unknown;
    };
    let Ok(latest) = Version::parse(&policy.version) else {
        return UpdateState::Unknown;
    };
    let Ok(min_ver) = Version::parse(&policy.minimum) else {
        return UpdateState::Unknown;
    };
    if min_ver > latest {
        return UpdateState::Unknown;
    }
    if cur < min_ver {
        UpdateState::Required
    } else if cur < latest {
        UpdateState::Optional
    } else {
        UpdateState::UpToDate
    }
}

/// 已检查到、等待用户确认安装的更新
#[derive(Default)]
pub struct PendingUpdate(Mutex<Option<Update>>);

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub current: String,
    pub version: String,
    pub notes: String,
    /// 低于最低可用版本，必须升级
    pub required: bool,
}

/// 发布流程可在 latest.json 里写入 `minimum`，低于它的版本必须升级；没有则为可选升级
fn is_required(current: &str, version: &str, manifest: &serde_json::Value) -> bool {
    let Some(minimum) = manifest["minimum"].as_str() else {
        return false;
    };
    let policy = UpdatePolicy {
        version: version.to_string(),
        minimum: minimum.to_string(),
        notes: String::new(),
    };
    evaluate_update(current, &policy) == UpdateState::Required
}

pub async fn check(app: &AppHandle, pending: &PendingUpdate) -> Result<Option<UpdateInfo>, String> {
    let updater = app
        .updater_builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("初始化升级组件失败: {e}"))?;
    let found = updater
        .check()
        .await
        .map_err(|e| format!("检查更新失败，请确认能访问 GitHub: {e}"))?;
    let info = found.as_ref().map(|u| UpdateInfo {
        current: u.current_version.clone(),
        version: u.version.clone(),
        notes: u.body.clone().unwrap_or_default(),
        required: is_required(&u.current_version, &u.version, &u.raw_json),
    });
    *pending.0.lock().map_err(|_| "升级状态异常，请重启应用".to_string())? = found;
    Ok(info)
}

/// 下载并安装。安装包签名与内置公钥不符时会被拒绝。进度通过 update-progress 事件上报（0~100）。
pub async fn install(app: &AppHandle, pending: &PendingUpdate) -> Result<(), String> {
    let mut update = pending
        .0
        .lock()
        .map_err(|_| "升级状态异常，请重启应用".to_string())?
        .clone()
        .ok_or_else(|| "没有待安装的更新，请重新检查".to_string())?;
    // 20 秒只用于检查；安装包较大，下载不设总时长
    update.timeout = None;

    let mut received = 0u64;
    let mut last = 0u64;
    let bytes = update
        .download(
            |chunk, total| {
                received += chunk as u64;
                let percent = total.filter(|t| *t > 0).map_or(0, |t| (received * 100 / t).min(100));
                if percent != last {
                    last = percent;
                    let _ = app.emit("update-progress", percent);
                }
            },
            || {},
        )
        .await
        .map_err(|e| format!("下载更新失败: {e}"))?;
    update.install(bytes).map_err(|e| {
        if cfg!(target_os = "macos") {
            format!("安装更新失败: {e}。请先把应用移到“应用程序”文件夹再升级")
        } else {
            format!("安装更新失败: {e}")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering_and_force_upgrade() {
        let p = UpdatePolicy {
            version: "0.10.0".to_string(),
            minimum: "0.9.0".to_string(),
            notes: "security".to_string(),
        };
        assert_eq!(evaluate_update("0.8.9", &p), UpdateState::Required);
        assert_eq!(evaluate_update("0.9.0", &p), UpdateState::Optional);
        assert_eq!(evaluate_update("0.10.0", &p), UpdateState::UpToDate);
    }

    #[test]
    fn invalid_policy_never_forces() {
        let bad = UpdatePolicy {
            version: "0.1.0".to_string(),
            minimum: "0.2.0".to_string(),
            notes: String::new(),
        };
        assert_eq!(evaluate_update("0.1.0", &bad), UpdateState::Unknown);
    }

    #[test]
    fn manifest_minimum_decides_required() {
        let forced = serde_json::json!({"minimum": "0.9.2"});
        assert!(is_required("0.9.0", "0.9.2", &forced));
        assert!(!is_required("0.9.2", "0.9.3", &forced));
        assert!(!is_required("0.9.0", "0.9.2", &serde_json::json!({})));
    }
}

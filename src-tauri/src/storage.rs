use chrono::Local;
use serde::de::{DeserializeOwned, IgnoredAny};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 数据文件自动恢复/隔离时的提示，由前端启动后取走并展示给用户
static NOTICES: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn push_notice(msg: String) {
    if let Ok(mut n) = NOTICES.lock() {
        n.push(msg);
    }
}

pub fn take_notices() -> Vec<String> {
    NOTICES.lock().map(|mut n| std::mem::take(&mut *n)).unwrap_or_default()
}

/// 返回平台标准应用数据目录（不依赖启动工作目录）
pub fn app_data_dir() -> Result<PathBuf, String> {
    let base = dirs::data_local_dir()
        .or_else(dirs::home_dir)
        .ok_or_else(|| "无法定位系统应用数据目录".to_string())?;
    let dir = base.join("com.mjgroup.interview-copilot");
    fs::create_dir_all(&dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
    Ok(dir)
}

fn is_valid_json(path: &Path) -> bool {
    fs::read(path)
        .map(|b| serde_json::from_slice::<IgnoredAny>(&b).is_ok())
        .unwrap_or(false)
}

/// 原子写入：同目录临时文件落盘后 rename；仅当现有文件完好时才刷新 `.bak`，避免损坏内容盖掉好备份
pub fn atomic_write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let content =
        serde_json::to_string_pretty(value).map_err(|e| format!("序列化 JSON 失败: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::File::create(&tmp)
        .and_then(|mut f| {
            f.write_all(content.as_bytes())?;
            f.sync_all()
        })
        .map_err(|e| format!("写入临时文件失败: {e}"))?;
    if is_valid_json(path) {
        let _ = fs::copy(path, path.with_extension("json.bak"));
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("原子替换文件失败: {e}")
    })?;
    Ok(())
}

/// 把无法解析的文件改名保留，返回保留后的路径
pub fn quarantine(path: &Path) -> Result<PathBuf, String> {
    let stamp = Local::now().format("%Y%m%d_%H%M%S%3f");
    let kept = path.with_extension(format!("json.corrupt-{stamp}"));
    fs::rename(path, &kept).map_err(|e| format!("保留损坏文件失败: {e}"))?;
    Ok(kept)
}

/// 读取 JSON：文件不存在返回 `None`；解析失败时改用 `.bak` 恢复（原文件改名保留）；
/// 备份也不可用则返回错误，且不改动原文件。绝不把「读取失败」当成「没有数据」。
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let bytes = fs::read(path).map_err(|e| format!("读取 {} 失败: {e}", path.display()))?;
    let err = match serde_json::from_slice::<T>(&bytes) {
        Ok(v) => return Ok(Some(v)),
        Err(e) => e,
    };
    let bak = path.with_extension("json.bak");
    let restored = fs::read(&bak)
        .ok()
        .and_then(|b| serde_json::from_slice::<T>(&b).ok());
    let Some(value) = restored else {
        return Err(format!(
            "数据文件 {} 已损坏（{err}），备份也无法读取。原文件未被改动，请先备份或修复该文件",
            path.display()
        ));
    };
    let kept = quarantine(path)?;
    fs::copy(&bak, path).map_err(|e| format!("从备份恢复失败: {e}"))?;
    push_notice(format!(
        "数据文件损坏，已从上一份备份恢复；损坏的原文件保留在 {}",
        kept.display()
    ));
    Ok(Some(value))
}

/// 每天保留一份完好的快照，最多 `keep` 份。`.bak` 每次保存都会刷新，不足以找回更早的数据
pub fn daily_snapshot(path: &Path, keep: usize) {
    let (Some(parent), Some(stem)) = (path.parent(), path.file_stem().and_then(|s| s.to_str())) else {
        return;
    };
    let dir = parent.join("backups");
    let prefix = format!("{stem}-");
    let target = dir.join(format!("{prefix}{}.json", Local::now().format("%Y%m%d")));
    if target.exists() || fs::create_dir_all(&dir).is_err() || fs::copy(path, &target).is_err() {
        return;
    }
    let Ok(entries) = fs::read_dir(&dir) else { return };
    let mut snaps: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".json"))
        })
        .collect();
    snaps.sort();
    for old in snaps.iter().rev().skip(keep) {
        let _ = fs::remove_file(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ic_storage_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir.join("data.json")
    }

    #[test]
    fn missing_file_is_none() {
        assert_eq!(read_json::<Vec<u32>>(&temp_file()).unwrap(), None);
    }

    #[test]
    fn corrupt_file_restores_from_backup_and_keeps_original() {
        let p = temp_file();
        atomic_write_json(&p, &vec![1u32]).unwrap();
        atomic_write_json(&p, &vec![1u32, 2]).unwrap();
        fs::write(&p, b"[1, 2").unwrap();

        assert_eq!(read_json::<Vec<u32>>(&p).unwrap(), Some(vec![1]));
        assert_eq!(read_json::<Vec<u32>>(&p).unwrap(), Some(vec![1]));
        let kept = fs::read_dir(p.parent().unwrap())
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains("corrupt-"));
        assert!(kept);
    }

    #[test]
    fn corrupt_file_without_backup_errors_and_is_untouched() {
        let p = temp_file();
        fs::write(&p, b"{oops").unwrap();
        assert!(read_json::<Vec<u32>>(&p).is_err());
        assert_eq!(fs::read(&p).unwrap(), b"{oops");
    }

    #[test]
    fn corrupt_file_never_overwrites_good_backup() {
        let p = temp_file();
        atomic_write_json(&p, &vec![1u32]).unwrap();
        atomic_write_json(&p, &vec![2u32]).unwrap();
        fs::write(&p, b"broken").unwrap();
        atomic_write_json(&p, &vec![3u32]).unwrap();
        let bak: Vec<u32> =
            serde_json::from_slice(&fs::read(p.with_extension("json.bak")).unwrap()).unwrap();
        assert_eq!(bak, vec![1]);
    }

    #[test]
    fn daily_snapshot_prunes_oldest() {
        let p = temp_file();
        atomic_write_json(&p, &vec![1u32]).unwrap();
        let dir = p.parent().unwrap().join("backups");
        fs::create_dir_all(&dir).unwrap();
        for d in ["20200101", "20200102", "20200103"] {
            fs::write(dir.join(format!("data-{d}.json")), b"[]").unwrap();
        }
        daily_snapshot(&p, 2);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        assert!(!dir.join("data-20200102.json").exists());
        assert!(dir.join("data-20200103.json").exists());
    }
}

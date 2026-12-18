use semver::Version;
use serde::{Deserialize, Serialize};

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
}

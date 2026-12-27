//! Only known (code, stage) pairs can authorize a recovery action.
//! In particular only a failed sync follows publication of a private tar.
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerFailure {
    SetupBusy,
    OwnerBusy,
    VerificationBusy,
    Poisoned,
    Pending,
    SetupUnreadable,
    LedgerUnreadable,
    Disconnected,
    RecoveryRequired,
    RootChanged,
    HistoryChanged,
    IdentityDenied,
    IdentityUnavailable,
    Snapshot,
    Archive,
    Verification,
    Publish,
    Sync,
    Migration,
    InvalidRequest,
    Internal,
    Unknown,
}

impl OwnerFailure {
    pub fn from_reply(reply: &Value) -> Self {
        use OwnerFailure::*;
        if reply["ok"] != false {
            return Unknown;
        }
        match (reply["code"].as_str(), reply["stage"].as_str()) {
            (Some("busy"), Some("setup")) => SetupBusy,
            (Some("busy"), Some("owner")) => OwnerBusy,
            (Some("busy"), Some("verify")) => VerificationBusy,
            (Some("poisoned"), Some("owner")) => Poisoned,
            (Some("pending"), Some("ledger")) => Pending,
            (Some("state_unreadable"), Some("setup")) => SetupUnreadable,
            (Some("state_unreadable"), Some("ledger")) => LedgerUnreadable,
            (Some("owner_unavailable"), Some("owner")) => Disconnected,
            (Some("recovery_required"), Some("owner")) => RecoveryRequired,
            (Some("workspace_changed"), Some("setup")) => RootChanged,
            (Some("workspace_changed"), Some("verify")) => HistoryChanged,
            (Some("identity_denied"), Some("identity")) => IdentityDenied,
            (Some("identity_unavailable"), Some("identity")) => IdentityUnavailable,
            (Some("snapshot_failed"), Some("snapshot")) => Snapshot,
            (Some("archive_failed"), Some("archive")) => Archive,
            (Some("verification_failed"), Some("verify")) => Verification,
            (Some("publish_failed"), Some("publish")) => Publish,
            (Some("sync_failed"), Some("sync")) => Sync,
            (Some("migration_failed"), Some("migration")) => Migration,
            (Some("invalid_request"), Some("request")) => InvalidRequest,
            (Some("internal"), Some("handoff")) => Internal,
            _ => Unknown,
        }
    }

    fn guidance(self) -> &'static str {
        use OwnerFailure::*;
        match self {
            SetupBusy | OwnerBusy | VerificationBusy => "工作区正忙，请等当前操作结束后再核对。",
            Poisoned | Disconnected => "本机会话已中断，请保留数据，重新打开应用核对工作区。",
            Pending => "仍有未决操作，请先在原工作区核对操作结果。不要重复提交。",
            SetupUnreadable => "无法读取工作区状态，请保留数据，检查应用存储。",
            LedgerUnreadable => "无法读取操作记录，请保留原记录，核对操作结果后再继续。",
            RecoveryRequired => "上次写入结果不明，请重新打开应用核对原请求。不要重复提交。",
            RootChanged | HistoryChanged => "工作区或迁移记录有变化，请先核对当前工作区。",
            IdentityDenied => "当前身份无权备份，请由本机工作区的所有者操作。",
            IdentityUnavailable => "无法核对当前身份，请重新打开应用核对权限。",
            Snapshot => "未能创建工作区快照，请检查应用存储和可用空间。",
            Archive => "未能生成归档，请检查可用空间和备份大小。",
            Verification => "快照核验失败，请保留原库并检查工作区。",
            Publish | Sync => "无法在应用内保存可靠的归档，请检查可用空间。",
            Migration => "无法核对迁移副本，请保留原应用、数据与请求，重新核对。",
            InvalidRequest | Internal | Unknown => "未能识别或核对本机结果，请保留数据并重新核对。",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Changed,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileIssue {
    Source,
    Occupied,
    Unreadable,
    Access(Access),
    Unconfirmed,
    Mismatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Picker,
    Local,
    Owner(OwnerFailure),
    File(FileIssue),
}

impl Problem {
    pub(super) fn guidance(self) -> &'static str {
        use FileIssue::*;
        match self {
            Self::Picker => "无法读取所选位置，请检查设备的文件应用。",
            Self::Local => "无法读取或验证本机数据，请保留原应用与文件，检查可用空间。",
            Self::Owner(reason) => reason.guidance(),
            Self::File(Source) => "无法核对应用内的归档，请保留原库并检查应用存储。",
            Self::File(Occupied) => "所选文件已有内容，请保留原件，另建空文件。",
            Self::File(Unreadable) => "无法确认所选文件为空，请另建可回读的文件。",
            Self::File(Access(_)) => "无法核对当前授权，请先检查工作区与权限。",
            Self::File(Unconfirmed) => {
                "目标文件可能已写入，但未能完成核验。如需再次导出，请另建新文件。"
            }
            Self::File(Mismatch) => {
                "目标文件已写入，回读内容与原件不符。如需再次导出，请另建新文件。"
            }
        }
    }
}

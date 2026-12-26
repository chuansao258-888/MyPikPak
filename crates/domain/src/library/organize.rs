use serde::{Deserialize, Serialize};

/// Group key: factory family and canonical number (LIB-B35/B36). Two names with
/// the same number but a different family are different works.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FamilyNumber {
    pub family: String,
    pub number: String,
}

impl FamilyNumber {
    pub fn row_id(&self) -> String {
        format!("{}|{}", self.family, self.number)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizeEntryKind {
    Unit,
    Video,
    Picture,
    Subtitle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizeReason {
    SeveralUnits,
    LooseWithoutVideo,
    SeveralVideosNotParts,
    NotAllTogether,
    IncompleteIndex,
    DepthEnded,
    NameTaken,
    SameNumberDifferentName,
    Changed,
    UnfinishedWrite,
    NotIndexed,
    Failed,
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizeDecision {
    Pair,
    OwnFolder,
    MoveOnly,
    LeftOut,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeNameMismatch {
    pub unit_name: String,
    pub loose_name: String,
    pub better: Option<FamilyNumber>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeEntry {
    pub entry_id: String,
    pub parent_id: String,
    pub name: String,
    pub kind: OrganizeEntryKind,
    pub size_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeRow {
    pub key: FamilyNumber,
    pub decision: OrganizeDecision,
    pub reason: Option<OrganizeReason>,
    pub ticked: bool,
    /// The shape the group would have when moved; present for a pair left out
    /// only by LIB-B42 so the user can tick it.
    pub shape: Option<OrganizeDecision>,
    pub unit_id: Option<String>,
    pub target_folder_name: Option<String>,
    pub entries: Vec<OrganizeEntry>,
    pub mismatch: Option<OrganizeNameMismatch>,
}

impl OrganizeRow {
    pub fn row_id(&self) -> String {
        self.key.row_id()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizeNoticeReason {
    IncompleteIndex,
    DepthEnded,
    NotIndexed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizePlanNotice {
    pub folder_id: String,
    pub name: String,
    pub reason: OrganizeNoticeReason,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeMetadataNote {
    pub folder_id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizePlan {
    pub plan_id: String,
    pub destination_id: String,
    pub all_together: bool,
    pub rows: Vec<OrganizeRow>,
    pub notices: Vec<OrganizePlanNotice>,
    pub metadata_kept: Vec<OrganizeMetadataNote>,
    pub total: u32,
    pub ready: u32,
    pub left_out: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizePlanPage {
    pub rows: Vec<OrganizeRow>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizeRunStatus {
    Planned,
    Running,
    Stopped,
    Done,
    Failed,
    Undoing,
    Undone,
}

impl OrganizeRunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Running => "running",
            Self::Stopped => "stopped",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Undoing => "undoing",
            Self::Undone => "undone",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "planned" => Self::Planned,
            "running" => Self::Running,
            "stopped" => Self::Stopped,
            "done" => Self::Done,
            "failed" => Self::Failed,
            "undoing" => Self::Undoing,
            "undone" => Self::Undone,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizeEntryOutcome {
    Planned,
    Pending,
    Moved,
    Failed,
    SkippedChanged,
    SkippedUnfinished,
    Left,
    Undone,
    Unknown,
}

impl OrganizeEntryOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Pending => "pending",
            Self::Moved => "moved",
            Self::Failed => "failed",
            Self::SkippedChanged => "skipped_changed",
            Self::SkippedUnfinished => "skipped_unfinished",
            Self::Left => "left",
            Self::Undone => "undone",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "planned" => Self::Planned,
            "pending" => Self::Pending,
            "moved" => Self::Moved,
            "failed" => Self::Failed,
            "skipped_changed" => Self::SkippedChanged,
            "skipped_unfinished" => Self::SkippedUnfinished,
            "left" => Self::Left,
            "undone" => Self::Undone,
            "unknown" => Self::Unknown,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeRun {
    pub run_id: String,
    pub plan_id: String,
    pub status: OrganizeRunStatus,
    pub destination_id: String,
    pub all_together: bool,
    pub created_at: i64,
    pub started_at: i64,
    pub updated_at: i64,
    pub finished_at: Option<i64>,
    pub error_code: Option<String>,
    /// LIB-B45: when a rate-limited run or undo goes on again.
    pub resume_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeJournalEntry {
    pub run_id: String,
    pub seq: u32,
    pub group_key: String,
    pub entry_id: String,
    pub name: String,
    pub parent_before: String,
    pub intended_parent: String,
    pub request_id: Option<String>,
    pub outcome: OrganizeEntryOutcome,
    pub made_folder: Option<String>,
    pub is_folder_create: bool,
    pub updated_at: i64,
    /// LIB-B40/B46: what an undo pass left for this entry.
    pub left_reason: Option<String>,
    pub undo_request: bool,
    pub undo_left_reason: Option<OrganizeUndoLeftReason>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeProgressEvent {
    pub session_id: String,
    pub run_id: String,
    pub seq: u64,
    pub status: OrganizeRunStatus,
    pub total: u32,
    pub done: u32,
    pub moved: u32,
    pub skipped: u32,
    pub failed: u32,
    pub error_code: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeRunCounts {
    pub total: u32,
    pub done: u32,
    pub moved: u32,
    pub skipped: u32,
    pub failed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizeIssueOutcome {
    Skipped,
    Failed,
}

impl OrganizeIssueOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeIssue {
    pub group_key: String,
    pub name: String,
    pub outcome: OrganizeIssueOutcome,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeStatusView {
    pub seq: u64,
    pub run: OrganizeRun,
    pub counts: OrganizeRunCounts,
    pub current_name: Option<String>,
    pub can_undo: bool,
    pub issues: Vec<OrganizeIssue>,
    pub issues_total: u32,
    /// LIB-B46: counts and entries an undo pass restored, trashed or left.
    pub undo: OrganizeUndoResult,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizeUndoLeftReason {
    MovedAgain,
    Gone,
    Failed,
    NotEmpty,
}

impl OrganizeUndoLeftReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MovedAgain => "moved_again",
            Self::Gone => "gone",
            Self::Failed => "failed",
            Self::NotEmpty => "not_empty",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "moved_again" => Self::MovedAgain,
            "gone" => Self::Gone,
            "failed" => Self::Failed,
            "not_empty" => Self::NotEmpty,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeUndoLeft {
    pub entry_id: String,
    pub name: String,
    pub reason: OrganizeUndoLeftReason,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeUndoResult {
    pub restored: u32,
    pub trashed_folders: u32,
    pub left: Vec<OrganizeUndoLeft>,
    pub left_total: u32,
}

/// One row of the active search index read for the preview (LIB-B37).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrganizeIndexEntry {
    pub entry_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub folder: bool,
    pub category: String,
    pub size_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrganizeChildren {
    pub complete: bool,
    pub entries: Vec<OrganizeIndexEntry>,
}

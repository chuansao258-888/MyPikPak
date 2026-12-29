//! LUP wire contract (§9 of docs/plans/large-uploads.md): folder-job rows,
//! the pace, the totals, the failure pages and the file windows. The source
//! path never appears.

use mypikpak_core::transfers::{
    FolderControlAction, UploadFolderJobView, UploadFolderJobViewState, UploadFolderTotalView,
    UploadFoldersView, UploadPaceReason, UploadPaceState, UploadPaceView,
    ports::UploadFolderFailure,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

use super::common::required_nullable;

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadFolderJobStateDto {
    Counting,
    Waiting,
    Running,
    Paused,
    Stopped,
    Done,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadFolderJobDto {
    pub job_id: String,
    pub position: u32,
    pub name: String,
    pub target_folder_id: Option<String>,
    pub target_label: String,
    pub state: UploadFolderJobStateDto,
    pub reason: Option<String>,
    #[specta(type = Option<Number>)]
    pub files_total: Option<u64>,
    #[specta(type = Option<Number>)]
    pub bytes_total: Option<u64>,
    #[specta(type = Number)]
    pub files_done: u64,
    #[specta(type = Number)]
    pub bytes_done: u64,
    #[specta(type = Number)]
    pub files_failed: u64,
    #[specta(type = Number)]
    pub files_skipped: u64,
    #[specta(type = Number)]
    pub speed_bps: u64,
    pub sending: bool,
    #[specta(type = Number)]
    pub created_at_ms: u64,
    #[specta(type = Option<Number>)]
    pub completed_at_ms: Option<u64>,
}

impl From<UploadFolderJobView> for UploadFolderJobDto {
    // reuse-ignore: DTO From conversion for UploadFolderJobView; boundary mapping, name overlap only
    fn from(view: UploadFolderJobView) -> Self {
        Self {
            job_id: view.job_id,
            position: view.position,
            name: view.name,
            target_folder_id: view.target_folder_id.map(|id| id.0),
            target_label: view.target_label,
            state: match view.state {
                UploadFolderJobViewState::Counting => UploadFolderJobStateDto::Counting,
                UploadFolderJobViewState::Waiting => UploadFolderJobStateDto::Waiting,
                UploadFolderJobViewState::Running => UploadFolderJobStateDto::Running,
                UploadFolderJobViewState::Paused => UploadFolderJobStateDto::Paused,
                UploadFolderJobViewState::Stopped => UploadFolderJobStateDto::Stopped,
                UploadFolderJobViewState::Done => UploadFolderJobStateDto::Done,
            },
            reason: view.reason,
            files_total: view.files_total,
            bytes_total: view.bytes_total,
            files_done: view.files_done,
            bytes_done: view.bytes_done,
            files_failed: view.files_failed,
            files_skipped: view.files_skipped,
            speed_bps: view.speed_bps,
            sending: view.sending,
            created_at_ms: view.created_at_ms,
            completed_at_ms: view.completed_at_ms,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadPaceStateDto {
    Open,
    Closed,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadPaceReasonDto {
    Slowed,
    Network,
    Space,
    Traffic,
    Daily,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadPaceDto {
    pub state: UploadPaceStateDto,
    pub reason: Option<UploadPaceReasonDto>,
    #[specta(type = Option<Number>)]
    pub resumes_at_ms: Option<u64>,
}

impl From<UploadPaceView> for UploadPaceDto {
    // reuse-ignore: DTO From conversion for UploadPaceView; boundary mapping, name overlap only
    fn from(view: UploadPaceView) -> Self {
        Self {
            state: match view.state {
                UploadPaceState::Open => UploadPaceStateDto::Open,
                UploadPaceState::Closed => UploadPaceStateDto::Closed,
            },
            reason: view.reason.map(|reason| match reason {
                UploadPaceReason::Slowed => UploadPaceReasonDto::Slowed,
                UploadPaceReason::Network => UploadPaceReasonDto::Network,
                UploadPaceReason::Space => UploadPaceReasonDto::Space,
                UploadPaceReason::Traffic => UploadPaceReasonDto::Traffic,
                UploadPaceReason::Daily => UploadPaceReasonDto::Daily,
            }),
            resumes_at_ms: view.resumes_at_ms,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadFolderTotalDto {
    #[specta(type = Number)]
    pub folders_total: u64,
    #[specta(type = Number)]
    pub folders_done: u64,
    #[specta(type = Option<Number>)]
    pub files_total: Option<u64>,
    #[specta(type = Number)]
    pub files_done: u64,
    #[specta(type = Number)]
    pub files_failed: u64,
    #[specta(type = Option<Number>)]
    pub bytes_total: Option<u64>,
    #[specta(type = Number)]
    pub bytes_done: u64,
    #[specta(type = Number)]
    pub speed_bps: u64,
    #[specta(type = Option<Number>)]
    pub seconds_left: Option<u64>,
}

impl From<UploadFolderTotalView> for UploadFolderTotalDto {
    // reuse-ignore: DTO From conversion for UploadFolderTotalView; boundary mapping, name overlap only
    fn from(view: UploadFolderTotalView) -> Self {
        Self {
            folders_total: view.folders_total,
            folders_done: view.folders_done,
            files_total: view.files_total,
            files_done: view.files_done,
            files_failed: view.files_failed,
            bytes_total: view.bytes_total,
            bytes_done: view.bytes_done,
            speed_bps: view.speed_bps,
            seconds_left: view.seconds_left,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadFoldersDto {
    #[specta(type = Number)]
    pub revision: u64,
    pub jobs: Vec<UploadFolderJobDto>,
    pub pace: UploadPaceDto,
    pub total: UploadFolderTotalDto,
}

impl From<UploadFoldersView> for UploadFoldersDto {
    fn from(view: UploadFoldersView) -> Self {
        Self {
            revision: view.revision,
            jobs: view.jobs.into_iter().map(Into::into).collect(),
            pace: view.pace.into(),
            total: view.total.into(),
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadFoldersInput {
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadFolderControlActionDto {
    Pause,
    Resume,
    Cancel,
    RetryFailed,
    Remove,
}

impl From<UploadFolderControlActionDto> for FolderControlAction {
    fn from(value: UploadFolderControlActionDto) -> Self {
        match value {
            UploadFolderControlActionDto::Pause => Self::Pause,
            UploadFolderControlActionDto::Resume => Self::Resume,
            UploadFolderControlActionDto::Cancel => Self::Cancel,
            UploadFolderControlActionDto::RetryFailed => Self::RetryFailed,
            UploadFolderControlActionDto::Remove => Self::Remove,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadFolderControlInput {
    pub expected_session_id: String,
    pub job_ids: Vec<String>,
    pub action: UploadFolderControlActionDto,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadFolderFailuresInput {
    pub expected_session_id: String,
    pub job_id: String,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub cursor: Option<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadFolderFailureDto {
    pub task_id: String,
    pub relative_path: String,
    pub reason: Option<String>,
}

impl From<UploadFolderFailure> for UploadFolderFailureDto {
    fn from(value: UploadFolderFailure) -> Self {
        Self {
            task_id: value.task_id.0,
            relative_path: value.relative_path,
            reason: value.reason,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadFolderFailuresDto {
    pub items: Vec<UploadFolderFailureDto>,
    pub next_cursor: Option<String>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum FolderFileFilterDto {
    All,
    Sending,
    Waiting,
    Done,
    Failed,
}

impl From<FolderFileFilterDto> for mypikpak_core::transfers::FolderFileFilter {
    fn from(value: FolderFileFilterDto) -> Self {
        match value {
            FolderFileFilterDto::All => Self::All,
            FolderFileFilterDto::Sending => Self::Sending,
            FolderFileFilterDto::Waiting => Self::Waiting,
            FolderFileFilterDto::Done => Self::Done,
            FolderFileFilterDto::Failed => Self::Failed,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadFolderFilesInput {
    pub expected_session_id: String,
    pub job_id: String,
    pub filter: FolderFileFilterDto,
    #[specta(type = Number)]
    pub offset: usize,
    #[specta(type = Number)]
    pub limit: usize,
    pub fresh: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum FolderFileStateDto {
    Sending,
    Waiting,
    Done,
    Failed,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderFileDto {
    pub path: String,
    #[specta(type = Number)]
    pub size_bytes: u64,
    pub state: FolderFileStateDto,
    #[specta(type = Number)]
    pub bytes_done: u64,
    #[specta(type = Number)]
    pub speed_bps: u64,
    pub reason: Option<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderFileCountsDto {
    #[specta(type = Number)]
    pub sending: usize,
    #[specta(type = Number)]
    pub waiting: usize,
    #[specta(type = Number)]
    pub done: usize,
    #[specta(type = Number)]
    pub failed: usize,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadFolderFilesDto {
    pub source_readable: bool,
    #[specta(type = Number)]
    pub total: usize,
    pub counts: FolderFileCountsDto,
    pub items: Vec<FolderFileDto>,
}

impl From<mypikpak_core::transfers::FolderFilesWindow> for UploadFolderFilesDto {
    fn from(value: mypikpak_core::transfers::FolderFilesWindow) -> Self {
        use mypikpak_core::transfers::FolderFileState;
        Self {
            source_readable: value.source_readable,
            total: value.counts.sending
                + value.counts.waiting
                + value.counts.done
                + value.counts.failed,
            counts: FolderFileCountsDto {
                sending: value.counts.sending,
                waiting: value.counts.waiting,
                done: value.counts.done,
                failed: value.counts.failed,
            },
            items: value
                .items
                .into_iter()
                .map(|row| FolderFileDto {
                    path: row.path,
                    size_bytes: row.size_bytes,
                    state: match row.state {
                        FolderFileState::Sending => FolderFileStateDto::Sending,
                        FolderFileState::Waiting => FolderFileStateDto::Waiting,
                        FolderFileState::Done => FolderFileStateDto::Done,
                        FolderFileState::Failed => FolderFileStateDto::Failed,
                    },
                    bytes_done: row.bytes_done,
                    speed_bps: row.speed_bps,
                    reason: row.reason,
                })
                .collect(),
        }
    }
}

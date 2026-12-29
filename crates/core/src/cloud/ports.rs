use std::{future::Future, pin::Pin};

use mypikpak_domain::{
    cloud::{
        ArchiveEntry, ArchiveExtractState, CloudTaskId, CloudTaskKind, CloudTaskPreview,
        CloudTaskRecord, SecretPassword, TarPackReceipt, TarPackRequest, TarTaskSnapshot,
    },
    error::DomainError,
    session::AccountScope,
    transfers::OperationId,
};

pub type CloudFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;

/// Core-side clock port; desktop supplies the wall clock, tests a manual clock.
pub trait CloudClock: Send + Sync {
    /// Monotonic; deadlines and intervals only.
    fn now_ms(&self) -> u64;
    /// Wall clock, for a time that the page shows or compares.
    fn unix_ms(&self) -> u64;
    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> CloudFuture<'a, ()>;
}

#[derive(Clone, Debug)]
pub struct CloudCreateRequest {
    pub operation: OperationId,
    pub kind: CloudTaskKind,
    /// Raw URL or magnet text for user-typed lines; never persisted or logged.
    pub text: Option<String>,
    /// Safe display name of a native-picker torrent grant.
    pub torrent_display: Option<String>,
    pub target_folder_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudReceipt {
    pub task_id: CloudTaskId,
    /// CLIP-3b: preview metadata the CLD-01 reply carries with the task.
    pub preview: CloudTaskPreview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudListScope {
    Active,
    Completed,
    All,
}

impl CloudListScope {
    pub fn phase_filter(self) -> Option<&'static str> {
        match self {
            Self::Active => Some("PHASE_TYPE_PENDING,PHASE_TYPE_RUNNING,PHASE_TYPE_ERROR"),
            Self::Completed => Some("PHASE_TYPE_COMPLETE"),
            Self::All => None,
        }
    }
}

/// CLD-07 (`POST /tasks:clear`) selects the phases to clear. Official evidence
/// sends a phase list, so the scope never reaches the wire as a raw word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudClearScope {
    /// Everything the active listing covers: pending, running and failed.
    Active,
    /// Only finished tasks.
    Completed,
    /// Active plus completed phases in one call.
    All,
}

impl CloudClearScope {
    /// The `PHASE_TYPE_*` list for the scope (order is stable for tests).
    pub fn phases(self) -> &'static [&'static str] {
        match self {
            Self::Active => &[
                "PHASE_TYPE_PENDING",
                "PHASE_TYPE_RUNNING",
                "PHASE_TYPE_ERROR",
            ],
            Self::Completed => &["PHASE_TYPE_COMPLETE"],
            Self::All => &[
                "PHASE_TYPE_PENDING",
                "PHASE_TYPE_RUNNING",
                "PHASE_TYPE_ERROR",
                "PHASE_TYPE_COMPLETE",
            ],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudClearRequest {
    pub scope: CloudClearScope,
    /// BUB-2c/2d: the user's「同时删除云盘文件」choice, forwarded verbatim.
    pub delete_files: bool,
}

#[derive(Clone, Debug)]
pub struct CloudListRequest {
    pub scope: CloudListScope,
    pub cursor: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CloudPage {
    pub tasks: Vec<CloudTaskRecord>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloudTaskResult {
    Confirmed(CloudReceipt),
    Failed {
        retryable: bool,
    },
    /// The adapter can prove the original operation never created a task.
    Absent,
    Unknown,
}

/// CLD-09 (R4): the provider's pre-submit verdict for a link. Only `Ok`,
/// `Limited` and `Error` are officially observed values; any other wire value
/// is `Other` and never blocks the user (CLD-01 stays the real gate).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceStatus {
    Ok,
    Limited,
    Error,
    Other,
}

pub trait CloudRemote: Send + Sync {
    fn create_tar_pack<'a>(
        &'a self,
        _account: &'a AccountScope,
        _request: &'a TarPackRequest,
        _operation: &'a OperationId,
    ) -> CloudFuture<'a, TarPackReceipt> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn get_tar_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        _operation: &'a OperationId,
    ) -> CloudFuture<'a, TarTaskSnapshot> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn create_task<'a>(
        &'a self,
        account: &'a AccountScope,
        request: CloudCreateRequest,
    ) -> CloudFuture<'a, CloudReceipt>;
    fn list_tasks<'a>(
        &'a self,
        account: &'a AccountScope,
        request: CloudListRequest,
    ) -> CloudFuture<'a, CloudPage>;
    fn get_task<'a>(
        &'a self,
        account: &'a AccountScope,
        task: &'a CloudTaskId,
    ) -> CloudFuture<'a, CloudTaskRecord>;
    fn get_task_result<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, CloudTaskResult>;
    fn remove_task_record<'a>(
        &'a self,
        account: &'a AccountScope,
        task: &'a CloudTaskId,
        delete_files: bool,
    ) -> CloudFuture<'a, ()>;
    /// CLD-07: bulk-clear the scope's phases; replies with the cleared count.
    fn clear_tasks<'a>(
        &'a self,
        account: &'a AccountScope,
        request: CloudClearRequest,
    ) -> CloudFuture<'a, u32>;
    /// CLD-09: pre-submit resource availability for a raw link.
    fn resource_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        _link: &'a str,
    ) -> CloudFuture<'a, ResourceStatus> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

#[derive(Debug)]
pub struct ArchiveListRequest {
    pub archive_file_id: String,
    pub inner_path: String,
    pub cursor: Option<String>,
    pub password: Option<SecretPassword>,
}

#[derive(Clone, Debug)]
pub struct ArchivePage {
    pub archive_name: String,
    pub encrypted: bool,
    /// The provider chooses where extraction lands; no target may be sent.
    pub uses_default_destination: bool,
    pub entries: Vec<ArchiveEntry>,
    pub next_cursor: Option<String>,
}

#[derive(Debug)]
pub struct ExtractRequest {
    pub operation: OperationId,
    pub archive_file_id: String,
    /// `None` exactly when the listing used the default destination.
    pub target_folder_id: Option<String>,
    pub selected_paths: Vec<String>,
    pub password: Option<SecretPassword>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractReceipt {
    pub extract_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractStatus {
    pub state: ArchiveExtractState,
    pub completed_count: u32,
    pub total_count: u32,
    /// ARC-03 terminal `file_id`: result folder created next to the archive.
    pub result_folder_id: Option<String>,
    /// SPC-B02: the stable code of a quota refusal that ended the task; every
    /// other failure keeps `None` and the state's own wording.
    pub error_code: Option<String>,
    /// LC-131: ARC-03 wire progress (0..=100); `None` on the chain route.
    pub progress: Option<u8>,
}

pub trait ArchiveRemote: Send + Sync {
    fn list_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        request: ArchiveListRequest,
    ) -> CloudFuture<'a, ArchivePage>;
    fn start_extract<'a>(
        &'a self,
        account: &'a AccountScope,
        request: ExtractRequest,
    ) -> CloudFuture<'a, ExtractReceipt>;
    fn get_extract_status<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, ExtractStatus>;
}

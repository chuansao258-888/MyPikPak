use super::super::error::IpcError;
use super::common::{required_nullable, rfc3339_utc, safe_integer};
use mypikpak_domain::error::DomainError;
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudPickTorrentInput {
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TorrentPickDto {
    pub cancelled: bool,
    pub grant_id: Option<String>,
    pub display_name: Option<String>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudLineInput {
    pub index: u32,
    pub text: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudTorrentInput {
    pub index: u32,
    pub grant_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudPrecheckInput {
    pub expected_session_id: String,
    #[serde(default)]
    pub lines: Vec<CloudLineInput>,
    #[serde(default)]
    pub torrents: Vec<CloudTorrentInput>,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CloudTaskKindDto {
    Url,
    Magnet,
    Torrent,
}

impl From<mypikpak_domain::cloud::CloudTaskKind> for CloudTaskKindDto {
    fn from(kind: mypikpak_domain::cloud::CloudTaskKind) -> Self {
        use mypikpak_domain::cloud::CloudTaskKind;
        match kind {
            CloudTaskKind::Url => Self::Url,
            CloudTaskKind::Magnet => Self::Magnet,
            CloudTaskKind::Torrent => Self::Torrent,
        }
    }
}

impl From<CloudTaskKindDto> for mypikpak_domain::cloud::CloudTaskKind {
    fn from(kind: CloudTaskKindDto) -> Self {
        use mypikpak_domain::cloud::CloudTaskKind;
        match kind {
            CloudTaskKindDto::Url => CloudTaskKind::Url,
            CloudTaskKindDto::Magnet => CloudTaskKind::Magnet,
            CloudTaskKindDto::Torrent => CloudTaskKind::Torrent,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LineStatusDto {
    ValidUrl,
    ValidMagnet,
    TorrentPath,
    Empty,
    Duplicate,
    InvalidFormat,
    Unsupported,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LineCheckDto {
    pub index: u32,
    pub status: LineStatusDto,
    pub kind: Option<CloudTaskKindDto>,
    pub display_hint: String,
    /// SPC-B05: the size the link itself states, when it states one.
    #[specta(type = Option<Number>)]
    pub size_bytes: Option<u64>,
}

impl From<mypikpak_core::cloud::LineCheck> for LineCheckDto {
    fn from(check: mypikpak_core::cloud::LineCheck) -> Self {
        use mypikpak_core::cloud::LineStatus;
        Self {
            index: check.index,
            status: match check.status {
                LineStatus::ValidUrl => LineStatusDto::ValidUrl,
                LineStatus::ValidMagnet => LineStatusDto::ValidMagnet,
                LineStatus::TorrentPath => LineStatusDto::TorrentPath,
                LineStatus::Empty => LineStatusDto::Empty,
                LineStatus::Duplicate => LineStatusDto::Duplicate,
                LineStatus::InvalidFormat => LineStatusDto::InvalidFormat,
                LineStatus::Unsupported => LineStatusDto::Unsupported,
            },
            kind: check.kind.map(CloudTaskKindDto::from),
            display_hint: check.display_hint,
            size_bytes: check.size_bytes,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudCreateLineDto {
    pub index: u32,
    pub kind: CloudTaskKindDto,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub grant_id: Option<String>,
    pub operation_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudCreateInput {
    pub expected_session_id: String,
    pub request_id: String,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub target_folder_id: Option<String>,
    pub lines: Vec<CloudCreateLineDto>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CloudAdmissionOutcomeDto {
    Confirmed,
    Failed,
    OutcomeUnknown,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloudAdmissionDto {
    pub index: u32,
    pub operation_id: String,
    pub task_id: Option<String>,
    pub error_code: Option<String>,
    pub outcome: CloudAdmissionOutcomeDto,
    /// CLIP-3b: the preview card's file name / size, absent when the server
    /// did not report them.
    pub file_name: Option<String>,
    #[specta(type = Option<Number>)]
    pub file_size: Option<u64>,
    /// CLIP-3b: a `mypikpak-thumb://` handle issued by this window, never the
    /// provider's signed link.
    pub thumbnail_preview_url: Option<String>,
}

impl CloudAdmissionDto {
    pub fn new(
        index: u32,
        admission: mypikpak_domain::cloud::CloudAdmission,
        thumbnail_preview_url: Option<String>,
    ) -> Self {
        let (outcome, error_code) = match admission.error {
            None => (CloudAdmissionOutcomeDto::Confirmed, None),
            Some(DomainError::OutcomeUnknown) => (
                CloudAdmissionOutcomeDto::OutcomeUnknown,
                Some("outcome_unknown".to_string()),
            ),
            Some(error) => (
                CloudAdmissionOutcomeDto::Failed,
                Some(IpcError::from(error).code.to_string()),
            ),
        };
        Self {
            index,
            operation_id: admission.operation_id.0,
            task_id: admission.task_id.map(|task| task.0),
            error_code,
            outcome,
            file_name: admission.preview.file_name,
            file_size: admission.preview.file_size,
            thumbnail_preview_url,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudReconcileInput {
    pub expected_session_id: String,
    pub operation_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CloudReconcileOutcomeDto {
    Confirmed,
    Failed,
    Unknown,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloudReconcileResultDto {
    pub operation_id: String,
    pub outcome: CloudReconcileOutcomeDto,
    pub task_id: Option<String>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudListInput {
    pub expected_session_id: String,
    #[serde(default)]
    pub cursor: Option<String>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudTasksSnapshotInput {
    pub expected_session_id: String,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CloudTaskStateDto {
    Queued,
    Running,
    Paused,
    Completed,
    Failed,
    Removed,
    OutcomeUnknown,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloudTaskDto {
    pub task_id: String,
    pub kind: CloudTaskKindDto,
    pub state: CloudTaskStateDto,
    pub file_name: String,
    #[specta(type = Option<Number>)]
    pub size_bytes: Option<u64>,
    pub progress_permille: u32,
    pub error_code: Option<String>,
    /// UI-64: only the `finished` tasks of a snapshot have one.
    pub completed_at: Option<String>,
}

impl TryFrom<mypikpak_core::cloud::CloudTaskView> for CloudTaskDto {
    type Error = DomainError;

    fn try_from(view: mypikpak_core::cloud::CloudTaskView) -> Result<Self, Self::Error> {
        use mypikpak_domain::cloud::CloudTaskState;
        Ok(Self {
            task_id: view.task_id.0,
            kind: view.kind.into(),
            state: match view.state {
                CloudTaskState::Queued => CloudTaskStateDto::Queued,
                CloudTaskState::Running => CloudTaskStateDto::Running,
                CloudTaskState::Paused => CloudTaskStateDto::Paused,
                CloudTaskState::Completed => CloudTaskStateDto::Completed,
                CloudTaskState::Failed => CloudTaskStateDto::Failed,
                CloudTaskState::Removed => CloudTaskStateDto::Removed,
                CloudTaskState::OutcomeUnknown => CloudTaskStateDto::OutcomeUnknown,
            },
            file_name: view.file_name,
            size_bytes: view.size_bytes.map(safe_integer).transpose()?,
            progress_permille: view.progress_permille,
            error_code: view.error_code,
            completed_at: view.completed_at_ms.map(rfc3339_utc).transpose()?,
        })
    }
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PendingSubmissionDto {
    pub operation_id: String,
    pub line_index: u32,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloudListingDto {
    pub tasks: Vec<CloudTaskDto>,
    pub next_cursor: Option<String>,
    pub pending: Vec<PendingSubmissionDto>,
}

impl CloudListingDto {
    /// STU-B04: snapshot cursors are session-local; the silent refresh sets
    /// the live continuation.
    pub(crate) fn into_snapshot(mut self) -> Self {
        self.next_cursor = None;
        self
    }
}

impl TryFrom<mypikpak_core::cloud::CloudListing> for CloudListingDto {
    type Error = DomainError;

    fn try_from(listing: mypikpak_core::cloud::CloudListing) -> Result<Self, Self::Error> {
        Ok(Self {
            tasks: listing
                .tasks
                .into_iter()
                .map(CloudTaskDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: listing.next_cursor,
            pending: listing
                .pending
                .into_iter()
                .map(|pending| PendingSubmissionDto {
                    operation_id: pending.operation_id.0,
                    line_index: pending.line_index,
                })
                .collect(),
        })
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudSubscribeInput {
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloudSnapshotDto {
    pub session_id: String,
    #[specta(type = Number)]
    pub revision: u64,
    pub polling: bool,
    pub unavailable: bool,
    pub active: Vec<CloudTaskDto>,
    pub unresolved: Vec<CloudTaskDto>,
    /// Tasks that ended while this session watched them, newest first.
    pub finished: Vec<CloudTaskDto>,
    pub completed_count: u32,
    pub failed_count: u32,
    #[specta(type = Number)]
    pub transferred_bytes: u64,
    #[specta(type = Number)]
    pub total_bytes: u64,
    pub tar_tasks: Vec<TarTaskSnapshotDto>,
}

impl TryFrom<mypikpak_core::cloud::CloudSnapshot> for CloudSnapshotDto {
    type Error = DomainError;

    fn try_from(snapshot: mypikpak_core::cloud::CloudSnapshot) -> Result<Self, Self::Error> {
        Ok(Self {
            session_id: snapshot.session_id,
            revision: safe_integer(snapshot.revision)?,
            polling: snapshot.polling,
            unavailable: snapshot.unavailable,
            active: snapshot
                .active
                .into_iter()
                .map(CloudTaskDto::try_from)
                .collect::<Result<_, _>>()?,
            unresolved: snapshot
                .unresolved
                .into_iter()
                .map(CloudTaskDto::try_from)
                .collect::<Result<_, _>>()?,
            finished: snapshot
                .finished
                .into_iter()
                .map(CloudTaskDto::try_from)
                .collect::<Result<_, _>>()?,
            completed_count: snapshot.completed_count,
            failed_count: snapshot.failed_count,
            transferred_bytes: safe_integer(snapshot.transferred_bytes)?,
            total_bytes: safe_integer(snapshot.total_bytes)?,
            tar_tasks: snapshot
                .tar_tasks
                .into_iter()
                .map(TarTaskSnapshotDto::try_from)
                .collect::<Result<_, _>>()?,
        })
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TarCreateInputDto {
    pub entry_ids: Vec<String>,
    pub origin_folder_id: Option<String>,
    pub file_name: String,
    pub expected_session_id: String,
    pub request_id: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TarUnpackInputDto {
    pub entry_ids: Vec<String>,
    pub origin_folder_id: Option<String>,
    pub expected_session_id: String,
    pub request_id: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TarStatusInputDto {
    pub operation_id: String,
    pub expected_session_id: String,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TarTaskStateDto {
    Pending,
    Running,
    Confirmed,
    Failed,
    OutcomeUnknown,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TarTaskSnapshotDto {
    pub operation_id: String,
    pub state: TarTaskStateDto,
    pub file_name: Option<String>,
    pub origin_label: Option<String>,
    pub error_code: Option<String>,
}
impl TryFrom<mypikpak_domain::cloud::TarTaskSnapshot> for TarTaskSnapshotDto {
    type Error = DomainError;
    fn try_from(value: mypikpak_domain::cloud::TarTaskSnapshot) -> Result<Self, Self::Error> {
        Ok(Self {
            operation_id: value.operation_id.0,
            state: match value.state {
                mypikpak_domain::cloud::TarTaskState::Pending => TarTaskStateDto::Pending,
                mypikpak_domain::cloud::TarTaskState::Running => TarTaskStateDto::Running,
                mypikpak_domain::cloud::TarTaskState::Confirmed => TarTaskStateDto::Confirmed,
                mypikpak_domain::cloud::TarTaskState::Failed => TarTaskStateDto::Failed,
                mypikpak_domain::cloud::TarTaskState::OutcomeUnknown => {
                    TarTaskStateDto::OutcomeUnknown
                }
            },
            file_name: value.file_name,
            origin_label: value.origin_label,
            error_code: value.error_code,
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TarCreateResultDto {
    pub operation_id: String,
    pub state: TarTaskStateDto,
    pub replayed: bool,
    pub error_code: Option<String>,
    pub converted_ids: Vec<String>,
    pub stopped_id: Option<String>,
}
impl TryFrom<mypikpak_core::cloud::TarCreateResult> for TarCreateResultDto {
    type Error = DomainError;
    fn try_from(value: mypikpak_core::cloud::TarCreateResult) -> Result<Self, Self::Error> {
        let snapshot = TarTaskSnapshotDto::try_from(mypikpak_domain::cloud::TarTaskSnapshot {
            operation_id: value.operation_id,
            state: value.state,
            file_name: None,
            origin_label: None,
            error_code: value.error_code,
        })?;
        Ok(Self {
            operation_id: snapshot.operation_id,
            state: snapshot.state,
            replayed: value.replayed,
            error_code: snapshot.error_code,
            converted_ids: value.converted_ids,
            stopped_id: value.stopped_id,
        })
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudPollingInput {
    pub expected_session_id: String,
    pub enabled: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloudPollingDto {
    pub enabled: bool,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudRemoveInput {
    pub expected_session_id: String,
    pub task_id: String,
    /// BUB-2c「同时删除云盘文件」; absent callers keep the record-only default.
    #[serde(default)]
    pub delete_files: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloudRemoveResultDto {
    pub removed: bool,
}

/// BUB-2d: which bubble tab's tasks a clear covers. `active` is the cloud tab,
/// `completed` the 已完成 tab; `all` clears both phase sets.
#[derive(Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CloudClearScopeDto {
    Active,
    Completed,
    All,
}

impl From<CloudClearScopeDto> for mypikpak_core::cloud::ports::CloudClearScope {
    fn from(scope: CloudClearScopeDto) -> Self {
        use mypikpak_core::cloud::ports::CloudClearScope;
        match scope {
            CloudClearScopeDto::Active => CloudClearScope::Active,
            CloudClearScopeDto::Completed => CloudClearScope::Completed,
            CloudClearScopeDto::All => CloudClearScope::All,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudClearInput {
    pub expected_session_id: String,
    pub scope: CloudClearScopeDto,
    /// BUB-2d「同时删除云盘文件」, defaulting to the record-only clear.
    #[serde(default)]
    pub delete_files: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloudClearResultDto {
    pub cleared: u32,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudClipboardInput {
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardMagnetDto {
    pub found: bool,
    pub grant_id: Option<String>,
    pub display_hint: Option<String>,
    pub kind: Option<ClipboardLinkKindDto>,
}

/// CLIP-1: normalized share link hit. Deliberately without `Debug` so the
/// passcode cannot reach any log or diagnostic formatting (SEC-01).
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardShareDto {
    pub url: String,
    pub passcode: Option<String>,
}

impl From<mypikpak_core::clipboard::ShareLink> for ClipboardShareDto {
    fn from(value: mypikpak_core::clipboard::ShareLink) -> Self {
        Self {
            url: value.url,
            passcode: value.passcode,
        }
    }
}

/// CLD-LINK-1d: clipboard link handoff. Deliberately without `Debug` and
/// without the raw URI: the link only travels back as a one-shot grant id
/// (SEC-01). `fingerprint` is the dedupe key, `displayName` is display-safe.
#[derive(Clone, Copy, Serialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum ClipboardLinkKindDto {
    Magnet,
    Ed2k,
    Thunder,
    Ftp,
}

impl From<mypikpak_core::clipboard::ClipboardLinkKind> for ClipboardLinkKindDto {
    fn from(kind: mypikpak_core::clipboard::ClipboardLinkKind) -> Self {
        use mypikpak_core::clipboard::ClipboardLinkKind;
        match kind {
            ClipboardLinkKind::Magnet => Self::Magnet,
            ClipboardLinkKind::Ed2k => Self::Ed2k,
            ClipboardLinkKind::Thunder => Self::Thunder,
            ClipboardLinkKind::Ftp => Self::Ftp,
        }
    }
}

impl From<&str> for ClipboardLinkKindDto {
    fn from(label: &str) -> Self {
        use mypikpak_core::clipboard::ClipboardLinkKind;
        let kind = match label {
            "magnet" => ClipboardLinkKind::Magnet,
            "ed2k" => ClipboardLinkKind::Ed2k,
            "thunder" => ClipboardLinkKind::Thunder,
            "ftp" => ClipboardLinkKind::Ftp,
            // The core parser only emits those four kinds.
            _ => ClipboardLinkKind::Magnet,
        };
        Self::from(kind)
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardMagnetHitDto {
    pub kind: ClipboardLinkKindDto,
    pub grant_id: String,
    pub fingerprint: String,
    pub display_name: String,
}

impl From<crate::wiring::ClipboardMagnetHit> for ClipboardMagnetHitDto {
    fn from(value: crate::wiring::ClipboardMagnetHit) -> Self {
        Self {
            kind: ClipboardLinkKindDto::from(value.kind.as_str()),
            grant_id: value.grant_id,
            fingerprint: value.fingerprint,
            display_name: value.display_name,
        }
    }
}

/// LC-115: safe share hit reference sent to a popup or the workspace. Neither
/// the share code nor the passcode is included.
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipPopupShareDto {
    pub grant_id: String,
    pub has_passcode: bool,
}

impl From<crate::wiring::clip_popup::ClipPopupShare> for ClipPopupShareDto {
    fn from(value: crate::wiring::clip_popup::ClipPopupShare) -> Self {
        Self {
            grant_id: value.grant_id,
            has_passcode: value.has_passcode,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudLinkPreviewInput {
    pub expected_session_id: String,
    pub grant_id: String,
}

/// CLD-PV-2/6: sanitized third-party preview. The cover is a `data:` URL the
/// renderer may draw directly (CSP already allows `data:`) — the webview never
/// talks to the third-party host.
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LinkPreviewDto {
    pub name: Option<String>,
    #[specta(type = Option<Number>)]
    pub size: Option<u64>,
    #[specta(type = Option<Number>)]
    pub file_count: Option<u32>,
    pub is_folder: bool,
    pub cover_data_url: Option<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ResourceStatusDto {
    Ok,
    Limited,
    Error,
    Unknown,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloudLinkPreviewDto {
    pub preview: Option<LinkPreviewDto>,
    pub resource_status: ResourceStatusDto,
}

impl From<mypikpak_core::cloud::LinkPreview> for LinkPreviewDto {
    fn from(preview: mypikpak_core::cloud::LinkPreview) -> Self {
        Self {
            name: preview.name,
            size: preview.size_bytes,
            file_count: preview.file_count,
            is_folder: preview.is_folder,
            cover_data_url: preview
                .cover
                .map(|cover| format!("data:{};base64,{}", cover.mime, base64(&cover.bytes))),
        }
    }
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        out.push(ALPHABET[(b[0] >> 2) as usize] as char);
        out.push(ALPHABET[(((b[0] & 0x03) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(((b[1] & 0x0f) << 2) | (b[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(b[2] & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

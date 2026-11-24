use super::error::IpcError;
use mypikpak_core::drive::ReconcileOutcome;
use mypikpak_core::session::{LoginEvent, LoginStep, LogoutInput, Projection, SessionEvent};
use mypikpak_core::transfers::{
    ControlOutcome, EnqueueOutcome, RemoveOutcome, RevealResult, RevealStatus, TransferEvent,
    TransferSnapshot, TransferTaskView, TransferUpdate,
};
use mypikpak_core::trash::{DeleteOutcome, EmptyResult, TrashListOutcome};
use mypikpak_domain::capability::{
    CapabilityFamily, CatalogOperation, EvidenceLevel, Module, OperationId, Status, Surface,
};
use mypikpak_domain::drive::{
    BatchItemResult, DriveAncestor, DriveEntry, DriveEntryDetail, DriveFacet, DriveFacetQuery,
    DriveListQuery, DrivePage, EntryCategory, EntryId, EntryKind, FilterCategory,
    FolderCreateOutcome, FolderStats, MutationOutcome, RenameOutcome, SortDirection, SortField,
};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::search::{
    CoverageCompleteness, CoverageReason, CoverageSource, SearchFilter, SearchHit,
    SearchIndexPhase, SearchIndexState,
};
use mypikpak_domain::session::{AttemptId, LoginAttemptOutcome, SessionPhase, SessionSnapshot};
use mypikpak_domain::share::{
    CreatedShare, ExternalUnavailableReason, ResolveOutcome, ShareExpiration, ShareListPage,
    ShareRecord, ShareSort, ShareStatus, ShareStatusFilter,
};
use mypikpak_domain::transfers::{
    TransferKind, TransferState, UploadAdmission, UploadCandidate, UploadCandidateKind,
};
use mypikpak_domain::trash::{ConfirmationScope, ConfirmationTicket, TrashEntry, TrashListQuery};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareCreateInputDto {
    pub entry_ids: Vec<String>,
    pub expiration: ShareExpiration,
    pub require_password: bool,
    pub request_id: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareCopyInputDto {
    pub share_url: String,
    #[serde(default)]
    pub passcode: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareListInputDto {
    #[serde(default)]
    pub status_filter: ShareStatusFilter,
    #[serde(default)]
    pub sort_key: Option<ShareSort>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareGetInputDto {
    pub share_id: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareUpdateInputDto {
    pub share_id: String,
    pub expiration: ShareExpiration,
    pub request_id: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareIssueInputDto {
    pub share_ids: Vec<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareRevokeInputDto {
    pub confirmation_token: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareResolveInputDto {
    pub share_code: String,
    #[serde(default)]
    pub passcode: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareSaveInputDto {
    pub share_code: String,
    #[serde(default)]
    pub passcode: Option<String>,
    pub item_ids: Vec<String>,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub target_folder_id: Option<String>,
    pub request_id: String,
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareRecordDto {
    id: String,
    name: String,
    status: ShareStatus,
    expiration_display_label: Option<String>,
    created_at: Option<String>,
    modified_at: Option<String>,
    #[specta(type = Option<Number>)]
    size_bytes: Option<u64>,
    #[specta(type = Option<Number>)]
    view_count: Option<u64>,
    #[specta(type = Option<Number>)]
    save_count: Option<u64>,
    #[specta(type = Option<Number>)]
    follower_count: Option<u64>,
    #[specta(type = Option<Number>)]
    file_count: Option<u64>,
}

impl TryFrom<ShareRecord> for ShareRecordDto {
    type Error = DomainError;

    fn try_from(record: ShareRecord) -> Result<Self, Self::Error> {
        Ok(Self {
            id: record.id.0,
            name: record.name,
            status: record.status,
            expiration_display_label: record.expiration_display_label,
            created_at: record.created_at,
            modified_at: record.modified_at,
            size_bytes: record.size_bytes.map(safe_integer).transpose()?,
            view_count: record.view_count.map(safe_integer).transpose()?,
            save_count: record.save_count.map(safe_integer).transpose()?,
            follower_count: record.follower_count.map(safe_integer).transpose()?,
            file_count: record.file_count.map(safe_integer).transpose()?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareDetailDto {
    pub record: ShareRecordDto,
    pub share_url: String,
    pub passcode: Option<String>,
}
impl TryFrom<CreatedShare> for ShareDetailDto {
    type Error = DomainError;
    fn try_from(detail: CreatedShare) -> Result<Self, Self::Error> {
        Ok(Self {
            record: detail.record.try_into()?,
            share_url: detail.share_url,
            passcode: detail.passcode,
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareCreatedDto {
    #[serde(flatten)]
    pub detail: ShareDetailDto,
    pub clipboard_copied: bool,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareUpdatedDto {
    pub record: ShareRecordDto,
}

#[derive(Serialize, Type)]
pub struct ShareCopiedDto {
    pub copied: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareListPageDto {
    items: Vec<ShareRecordDto>,
    next_cursor: Option<String>,
    counts: Option<ShareListCountsDto>,
}
#[derive(Serialize, Type)]
struct ShareListCountsDto {
    #[specta(type = Number)]
    all: u64,
    #[specta(type = Number)]
    active: u64,
    #[specta(type = Number)]
    expired: u64,
}
impl TryFrom<ShareListPage> for ShareListPageDto {
    type Error = DomainError;
    fn try_from(value: ShareListPage) -> Result<Self, Self::Error> {
        let counts = value
            .counts
            .map(|counts| -> Result<_, DomainError> {
                Ok(ShareListCountsDto {
                    all: safe_integer(counts.all)?,
                    active: safe_integer(counts.active)?,
                    expired: safe_integer(counts.expired)?,
                })
            })
            .transpose()?;
        Ok(Self {
            items: value
                .items
                .into_iter()
                .map(ShareRecordDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: value.next_cursor,
            counts,
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareTicketDto {
    pub confirmation_token: String,
    pub share_ids: Vec<String>,
}
#[derive(Serialize, Type)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ShareResolveDto {
    Ok { snapshot: ExternalShareSnapshotDto },
    PasscodeRequired,
    Unavailable { reason: ExternalUnavailableReason },
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExternalShareSnapshotDto {
    title_label: Option<String>,
    items: Vec<SharedFileItemDto>,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct SharedFileItemDto {
    id: String,
    name: String,
    kind: String,
    #[specta(type = Option<Number>)]
    size_bytes: Option<u64>,
}
impl TryFrom<ResolveOutcome> for ShareResolveDto {
    type Error = DomainError;
    fn try_from(outcome: ResolveOutcome) -> Result<Self, Self::Error> {
        Ok(match outcome {
            ResolveOutcome::Ok(snapshot) => Self::Ok {
                snapshot: ExternalShareSnapshotDto {
                    title_label: snapshot.title_label,
                    items: snapshot
                        .items
                        .into_iter()
                        .map(|item| -> Result<_, DomainError> {
                            Ok(SharedFileItemDto {
                                id: item.id,
                                name: item.name,
                                kind: item.kind,
                                size_bytes: item.size_bytes.map(safe_integer).transpose()?,
                            })
                        })
                        .collect::<Result<_, _>>()?,
                },
            },
            ResolveOutcome::PasscodeRequired => Self::PasscodeRequired,
            ResolveOutcome::Unavailable { reason } => Self::Unavailable { reason },
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareSavedDto {
    pub results: Vec<BatchItemResultDto>,
    pub saved_count: u32,
    pub target_path_label: String,
}

fn required_nullable<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(deserializer)
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveListInputDto {
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    parent_id: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    filter_category: Option<FilterCategory>,
    #[serde(default)]
    sort_field: Option<SortField>,
    #[serde(default)]
    sort_direction: Option<SortDirection>,
    #[serde(default)]
    folders_first: Option<bool>,
    pub expected_session_id: String,
}

impl From<DriveListInputDto> for DriveListQuery {
    fn from(value: DriveListInputDto) -> Self {
        Self {
            parent_id: value.parent_id.map(EntryId),
            cursor: value.cursor,
            filter_category: value.filter_category.unwrap_or_default(),
            sort_field: value.sort_field.unwrap_or_default(),
            sort_direction: value.sort_direction.unwrap_or_default(),
            folders_first: value.folders_first.unwrap_or(true),
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveGetInputDto {
    pub entry_id: String,
    pub expected_session_id: String,
}

fn safe_integer(value: u64) -> Result<u64, DomainError> {
    (value <= 9_007_199_254_740_991)
        .then_some(value)
        .ok_or(DomainError::DriveInvalidResponse)
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveEntryDto {
    id: String,
    name: String,
    kind: EntryKind,
    category: EntryCategory,
    #[specta(type = Option<Number>)]
    size_bytes: Option<u64>,
    modified_at: Option<String>,
    starred: bool,
}

impl TryFrom<DriveEntry> for DriveEntryDto {
    type Error = DomainError;

    fn try_from(entry: DriveEntry) -> Result<Self, Self::Error> {
        Ok(Self {
            id: entry.id.0,
            name: entry.name,
            kind: entry.kind,
            category: entry.category,
            size_bytes: entry.size_bytes.map(safe_integer).transpose()?,
            modified_at: entry.modified_at,
            starred: entry.starred,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DrivePageDto {
    items: Vec<DriveEntryDto>,
    next_cursor: Option<String>,
}

impl TryFrom<DrivePage> for DrivePageDto {
    type Error = DomainError;

    fn try_from(page: DrivePage) -> Result<Self, Self::Error> {
        Ok(Self {
            items: page
                .items
                .into_iter()
                .map(DriveEntryDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: page.next_cursor,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct DriveAncestorDto {
    id: Option<String>,
    name: String,
}

impl From<DriveAncestor> for DriveAncestorDto {
    fn from(value: DriveAncestor) -> Self {
        Self {
            id: value.id.map(|id| id.0),
            name: value.name,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct FolderStatsDto {
    #[specta(type = Number)]
    folder_count: u64,
    #[specta(type = Number)]
    file_count: u64,
}

impl TryFrom<FolderStats> for FolderStatsDto {
    type Error = DomainError;

    fn try_from(stats: FolderStats) -> Result<Self, Self::Error> {
        Ok(Self {
            folder_count: safe_integer(stats.folder_count)?,
            file_count: safe_integer(stats.file_count)?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveEntryDetailDto {
    #[serde(flatten)]
    entry: DriveEntryDto,
    location_path: Vec<DriveAncestorDto>,
    created_at: Option<String>,
    folder_stats: Option<FolderStatsDto>,
}

impl TryFrom<DriveEntryDetail> for DriveEntryDetailDto {
    type Error = DomainError;

    fn try_from(detail: DriveEntryDetail) -> Result<Self, Self::Error> {
        Ok(Self {
            entry: detail.entry.try_into()?,
            location_path: detail
                .location_path
                .into_iter()
                .map(DriveAncestorDto::from)
                .collect(),
            created_at: detail.created_at,
            folder_stats: detail
                .folder_stats
                .map(FolderStatsDto::try_from)
                .transpose()?,
        })
    }
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitySnapshotDto {
    pub operations: Vec<CapabilityDescriptorDto>,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityDescriptorDto {
    pub operation_id: OperationId,
    pub capability_family: CapabilityFamily,
    pub surface: Surface,
    pub evidence_level: EvidenceLevel,
    pub status: Status,
    pub implemented_in_module: Module,
    pub enabled: bool,
}

impl From<(CatalogOperation, bool)> for CapabilityDescriptorDto {
    fn from((op, enabled): (CatalogOperation, bool)) -> Self {
        Self {
            operation_id: op.operation_id,
            capability_family: op.capability_family,
            surface: op.surface,
            evidence_level: op.evidence_level,
            status: op.status,
            implemented_in_module: op.implemented_in_module,
            enabled,
        }
    }
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionSnapshotDto {
    session_id: String,
    account_label: String,
}

impl From<SessionSnapshot> for SessionSnapshotDto {
    fn from(value: SessionSnapshot) -> Self {
        Self {
            session_id: value.session_id,
            account_label: value.account_label,
        }
    }
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LogoutFailureDto {
    error: IpcError,
    revision: u32,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionProjectionDto {
    phase: SessionPhase,
    session: Option<SessionSnapshotDto>,
    session_id: Option<String>,
    revision: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    logout_failure: Option<LogoutFailureDto>,
}

impl From<Projection> for SessionProjectionDto {
    fn from(value: Projection) -> Self {
        Self {
            phase: value.phase,
            session_id: value
                .session
                .as_ref()
                .map(|session| session.session_id.clone()),
            session: value.session.map(Into::into),
            revision: value.revision,
            logout_failure: value.logout_failure.map(|failure| LogoutFailureDto {
                error: failure.error.into(),
                revision: failure.revision,
            }),
        }
    }
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "snake_case")]
enum SessionEventKind {
    Snapshot,
    Delta,
}

#[derive(Debug, Serialize, Type)]
pub struct SessionEventDto {
    kind: SessionEventKind,
    #[serde(flatten)]
    projection: SessionProjectionDto,
}

impl From<SessionEvent> for SessionEventDto {
    fn from(value: SessionEvent) -> Self {
        Self {
            kind: if value.snapshot {
                SessionEventKind::Snapshot
            } else {
                SessionEventKind::Delta
            },
            projection: value.projection.into(),
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(deny_unknown_fields)]
pub struct SessionStartInput {}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionCancelInput {
    pub attempt_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionLogoutInput {
    #[serde(default)]
    expected_session_id: Option<String>,
    #[serde(default)]
    attempt_id: Option<String>,
    #[serde(default)]
    retry_revision: Option<u32>,
}

impl From<SessionLogoutInput> for LogoutInput {
    fn from(value: SessionLogoutInput) -> Self {
        Self {
            expected_session_id: value.expected_session_id,
            attempt_id: value.attempt_id.map(AttemptId),
            retry_revision: value.retry_revision,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StartedLoginDto {
    pub attempt_id: String,
}

#[derive(Serialize, Type)]
#[serde(untagged)]
pub enum LoginResultDto {
    Success {
        ok: bool,
        session: SessionSnapshotDto,
    },
    Failure {
        ok: bool,
        error: IpcError,
    },
}

#[derive(Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum LoginAttemptEvent {
    WaitingBrowser {
        attempt_id: String,
        seq: u32,
    },
    Verifying {
        attempt_id: String,
        seq: u32,
    },
    Settled {
        attempt_id: String,
        seq: u32,
        result: LoginResultDto,
    },
}

impl From<LoginEvent> for LoginAttemptEvent {
    fn from(value: LoginEvent) -> Self {
        let attempt_id = value.attempt_id.0;
        let seq = value.seq;
        match value.step {
            LoginStep::WaitingBrowser => Self::WaitingBrowser { attempt_id, seq },
            LoginStep::Verifying => Self::Verifying { attempt_id, seq },
            LoginStep::Settled(outcome) => Self::Settled {
                attempt_id,
                seq,
                result: match outcome {
                    LoginAttemptOutcome::Authenticated(session) => LoginResultDto::Success {
                        ok: true,
                        session: session.into(),
                    },
                    LoginAttemptOutcome::Failed(error) => LoginResultDto::Failure {
                        ok: false,
                        error: error.into(),
                    },
                },
            },
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveCreateFolderInputDto {
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub(crate) parent_id: Option<String>,
    pub name: String,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveRenameInputDto {
    pub entry_id: String,
    pub new_name: String,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveSetStarredInputDto {
    pub entry_ids: Vec<String>,
    pub starred: bool,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveListFoldersInputDto {
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub(crate) parent_id: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveBatchInputDto {
    pub entry_ids: Vec<String>,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub(crate) target_folder_id: Option<String>,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReconcileInputDto {
    pub mutation_receipt_id: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashMoveInputDto {
    pub entry_ids: Vec<String>,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashListInputDto {
    #[serde(default)]
    filter_category: Option<FilterCategory>,
    #[serde(default)]
    sort_direction: Option<SortDirection>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub expected_session_id: String,
}

impl From<TrashListInputDto> for TrashListQuery {
    fn from(value: TrashListInputDto) -> Self {
        Self {
            cursor: value.cursor,
            filter_category: value.filter_category.unwrap_or_default(),
            sort_direction: value.sort_direction.unwrap_or_default(),
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashRestoreInputDto {
    pub entry_ids: Vec<String>,
    #[serde(default)]
    pub(crate) target_folder_id: Option<String>,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ConfirmationScopeInputDto {
    DeleteSelected { target_ids: Vec<String> },
    EmptyAll,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashIssueConfirmationInputDto {
    pub scope: ConfirmationScopeInputDto,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashTokenInputDto {
    pub confirmation_token: String,
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BatchItemResultDto {
    entry_id: String,
    name: String,
    outcome: MutationOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    final_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    operation_id: Option<String>,
}

impl From<BatchItemResult> for BatchItemResultDto {
    fn from(item: BatchItemResult) -> Self {
        Self {
            entry_id: item.entry_id.0,
            name: item.name,
            outcome: item.outcome,
            final_name: item.final_name,
            code: item.code,
            operation_id: item.receipt.map(|receipt| receipt.0),
        }
    }
}

pub fn batch_results(items: Vec<BatchItemResult>) -> Vec<BatchItemResultDto> {
    items.into_iter().map(BatchItemResultDto::from).collect()
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BatchResultsDto {
    pub results: Vec<BatchItemResultDto>,
}

#[derive(Serialize, Type)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum CreateFolderResultDto {
    Created { entry: DriveEntryDto },
    NameConflict { suggested_name: String },
}

impl TryFrom<FolderCreateOutcome> for CreateFolderResultDto {
    type Error = DomainError;

    fn try_from(value: FolderCreateOutcome) -> Result<Self, Self::Error> {
        Ok(match value {
            FolderCreateOutcome::Created(entry) => Self::Created {
                entry: entry.try_into()?,
            },
            FolderCreateOutcome::NameConflict { suggested_name } => {
                Self::NameConflict { suggested_name }
            }
        })
    }
}

#[derive(Serialize, Type)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum RenameResultDto {
    Renamed { entry: DriveEntryDto },
    NameConflict { suggested_name: String },
}

impl TryFrom<RenameOutcome> for RenameResultDto {
    type Error = DomainError;

    fn try_from(value: RenameOutcome) -> Result<Self, Self::Error> {
        Ok(match value {
            RenameOutcome::Renamed(entry) => Self::Renamed {
                entry: entry.try_into()?,
            },
            RenameOutcome::NameConflict { suggested_name } => Self::NameConflict { suggested_name },
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveFoldersDto {
    items: Vec<DriveEntryDto>,
    next_cursor: Option<String>,
}

impl TryFrom<DrivePage> for DriveFoldersDto {
    type Error = DomainError;

    fn try_from(page: DrivePage) -> Result<Self, Self::Error> {
        Ok(Self {
            items: page
                .items
                .into_iter()
                .map(DriveEntryDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: page.next_cursor,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveBatchResultDto {
    pub results: Vec<BatchItemResultDto>,
    pub target_label: String,
}

#[derive(Serialize, Type)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ReconcileResultDto {
    Resolved { results: Vec<BatchItemResultDto> },
    Unresolved { results: Vec<BatchItemResultDto> },
}

impl From<ReconcileOutcome> for ReconcileResultDto {
    fn from(value: ReconcileOutcome) -> Self {
        match value {
            ReconcileOutcome::Resolved { results } => Self::Resolved {
                results: batch_results(results),
            },
            ReconcileOutcome::Unresolved { results } => Self::Unresolved {
                results: batch_results(results),
            },
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TrashEntryDto {
    id: String,
    name: String,
    kind: EntryKind,
    category: EntryCategory,
    #[specta(type = Option<Number>)]
    size_bytes: Option<u64>,
    deleted_at: Option<String>,
    original_parent_id: Option<String>,
    original_path_label: String,
    retention_label: Option<String>,
}

impl TryFrom<TrashEntry> for TrashEntryDto {
    type Error = DomainError;

    fn try_from(entry: TrashEntry) -> Result<Self, Self::Error> {
        Ok(Self {
            id: entry.id.0,
            name: entry.name,
            kind: entry.kind,
            category: entry.category,
            size_bytes: entry.size_bytes.map(safe_integer).transpose()?,
            deleted_at: entry.deleted_at,
            original_parent_id: entry.original_parent_id.map(|id| id.0),
            original_path_label: entry.original_path_label,
            retention_label: entry.retention_label,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TrashPageDto {
    items: Vec<TrashEntryDto>,
    next_cursor: Option<String>,
    #[specta(type = Number)]
    discovered_total_count: u64,
    #[specta(type = Number)]
    scope_epoch: u64,
}

impl TryFrom<TrashListOutcome> for TrashPageDto {
    type Error = DomainError;

    fn try_from(outcome: TrashListOutcome) -> Result<Self, Self::Error> {
        Ok(Self {
            items: outcome
                .page
                .items
                .into_iter()
                .map(TrashEntryDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: outcome.page.next_cursor,
            discovered_total_count: safe_integer(outcome.scope.discovered_total_count)?,
            scope_epoch: safe_integer(outcome.scope.scope_epoch)?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TrashRestoreResultDto {
    Restored {
        results: Vec<BatchItemResultDto>,
        target_label: String,
    },
    OriginalParentMissing {
        missing_entry_ids: Vec<String>,
        original_path_label: String,
    },
}

#[derive(Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ConfirmationScopeDto {
    DeleteSelected {
        target_ids: Vec<String>,
    },
    EmptyAll {
        #[specta(type = Number)]
        discovered_total_count: u64,
        #[specta(type = Number)]
        scope_epoch: u64,
    },
}

impl TryFrom<ConfirmationScope> for ConfirmationScopeDto {
    type Error = DomainError;

    fn try_from(value: ConfirmationScope) -> Result<Self, Self::Error> {
        Ok(match value {
            ConfirmationScope::DeleteSelected { target_ids } => Self::DeleteSelected {
                target_ids: target_ids.into_iter().map(|id| id.0).collect(),
            },
            ConfirmationScope::EmptyAll {
                discovered_total_count,
                scope_epoch,
            } => Self::EmptyAll {
                discovered_total_count: safe_integer(discovered_total_count)?,
                scope_epoch: safe_integer(scope_epoch)?,
            },
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmationTicketDto {
    confirmation_token: String,
    scope: ConfirmationScopeDto,
}

impl TryFrom<ConfirmationTicket> for ConfirmationTicketDto {
    type Error = DomainError;

    fn try_from(value: ConfirmationTicket) -> Result<Self, Self::Error> {
        Ok(Self {
            confirmation_token: value.token,
            scope: value.scope_binding.try_into()?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TrashDeleteResultDto {
    results: Vec<BatchItemResultDto>,
    #[specta(type = Number)]
    new_scope_epoch: u64,
    #[specta(type = Number)]
    remaining_total_count: u64,
}

impl TryFrom<DeleteOutcome> for TrashDeleteResultDto {
    type Error = DomainError;

    fn try_from(value: DeleteOutcome) -> Result<Self, Self::Error> {
        Ok(Self {
            results: batch_results(value.results),
            new_scope_epoch: safe_integer(value.new_scope_epoch)?,
            remaining_total_count: safe_integer(value.remaining_total_count)?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TrashEmptyResultDto {
    #[specta(type = Number)]
    deleted_total_count: u64,
    #[specta(type = Number)]
    new_scope_epoch: u64,
}

impl TryFrom<EmptyResult> for TrashEmptyResultDto {
    type Error = DomainError;

    fn try_from(value: EmptyResult) -> Result<Self, Self::Error> {
        Ok(Self {
            deleted_total_count: safe_integer(value.deleted_total_count)?,
            new_scope_epoch: safe_integer(value.new_scope_epoch)?,
        })
    }
}

fn rfc3339_utc(ms: u64) -> Result<String, DomainError> {
    let ms = safe_integer(ms)?;
    Ok(mypikpak_domain::time::format_rfc3339_utc_ms(ms as i64))
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferPickDirectoryInput {
    pub expected_session_id: String,
    pub pick: bool,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferEnqueueInput {
    pub entry_ids: Vec<String>,
    pub destination_grant: String,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferSnapshotInput {
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferControlInput {
    pub transfer_ids: Vec<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferRemoveInput {
    pub transfer_ids: Vec<String>,
    pub delete_local_files: bool,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferRevealInput {
    pub transfer_id: String,
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DestinationDescriptorDto {
    pub destination_grant: String,
    pub destination_label: String,
}

#[derive(Serialize, Type)]
#[serde(untagged)]
pub enum PickDirectoryResultDto {
    Cancelled {
        cancelled: bool,
    },
    Picked {
        cancelled: bool,
        destination: DestinationDescriptorDto,
    },
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TransferTaskDto {
    transfer_id: String,
    queue_kind: TransferKind,
    target_folder_id: Option<String>,
    source_reverify_required: bool,
    source_entry_id: String,
    name: String,
    category: EntryCategory,
    #[specta(type = Number)]
    transferred_bytes: u64,
    #[specta(type = Option<Number>)]
    total_bytes: Option<u64>,
    #[specta(type = Option<Number>)]
    speed_bytes_per_sec: Option<u64>,
    state: TransferState,
    destination_label: String,
    completed_at: Option<String>,
    can_delete_local_file: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<IpcError>,
}

impl TryFrom<TransferTaskView> for TransferTaskDto {
    type Error = DomainError;

    fn try_from(view: TransferTaskView) -> Result<Self, Self::Error> {
        let queue_kind = if view.upload.is_some() {
            TransferKind::Upload
        } else {
            TransferKind::Download
        };
        Ok(Self {
            transfer_id: view.transfer_id.0,
            queue_kind,
            target_folder_id: view
                .upload
                .as_ref()
                .and_then(|upload| upload.target_folder_id.as_ref().map(|id| id.0.clone())),
            source_reverify_required: view
                .upload
                .as_ref()
                .is_some_and(|upload| upload.source_reverify_required),
            source_entry_id: view.source_entry_id.0,
            name: view.name,
            category: view.category,
            transferred_bytes: safe_integer(view.transferred_bytes)?,
            total_bytes: view.total_bytes.map(safe_integer).transpose()?,
            speed_bytes_per_sec: view.speed_bytes_per_sec.map(safe_integer).transpose()?,
            state: view.state,
            destination_label: view.destination_label,
            completed_at: view.completed_at_ms.map(rfc3339_utc).transpose()?,
            can_delete_local_file: view.can_delete_local_file,
            error: view.error_code.as_deref().map(|code| {
                let mut error = IpcError::from_stable_code(code);
                if queue_kind == TransferKind::Upload {
                    error.message_key = match code {
                        "restarted" => "upload.restarted",
                        "network_failed" => "upload.network_failed",
                        _ => error.message_key,
                    };
                    if code == "file_failed" {
                        error.retry = mypikpak_domain::error::RetryPolicy::None;
                    }
                }
                if code == "outcome_unknown" {
                    error.operation_id = view.upload.map(|upload| upload.operation_id.0);
                }
                error
            }),
        })
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadPickMode {
    Files,
    Folder,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadPickInput {
    pub expected_session_id: String,
    pub mode: UploadPickMode,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadEnqueueInput {
    pub expected_session_id: String,
    pub request_id: String,
    pub source_grant_ids: Vec<String>,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub target_folder_id: Option<String>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadReconcileInput {
    pub expected_session_id: String,
    pub upload_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadCandidateKindDto {
    File,
    Directory,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadCandidateDto {
    source_grant_id: String,
    kind: UploadCandidateKindDto,
    display_name: String,
    relative_dir: String,
    file_count: u32,
    empty_directory_count: u32,
    #[specta(type = Number)]
    total_bytes: u64,
}

impl UploadCandidateDto {
    pub fn new(
        candidate: UploadCandidate,
        empty_directory_count: u32,
    ) -> Result<Self, DomainError> {
        Ok(Self {
            source_grant_id: candidate.source_grant_id.0,
            kind: match candidate.kind {
                UploadCandidateKind::File => UploadCandidateKindDto::File,
                UploadCandidateKind::Directory => UploadCandidateKindDto::Directory,
            },
            display_name: candidate.display_name,
            relative_dir: candidate.relative_dir,
            file_count: candidate.file_count,
            empty_directory_count,
            total_bytes: safe_integer(candidate.total_bytes)?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadPickResultDto {
    pub cancelled: bool,
    pub candidates: Vec<UploadCandidateDto>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadAdmissionItemDto {
    candidate: UploadCandidateDto,
    upload_id: Option<String>,
    error_code: Option<String>,
    empty_directory: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadAdmissionDto {
    request_id: String,
    items: Vec<UploadAdmissionItemDto>,
    accepted_count: u32,
    rejected_count: u32,
    expanded_file_count: u32,
    empty_directory_count: u32,
}

impl TryFrom<UploadAdmission> for UploadAdmissionDto {
    type Error = DomainError;

    fn try_from(value: UploadAdmission) -> Result<Self, Self::Error> {
        let accepted_count = value
            .items
            .iter()
            .filter(|item| item.upload_id.is_some())
            .count() as u32;
        let rejected_count = value
            .items
            .iter()
            .filter(|item| item.error_code.is_some())
            .count() as u32;
        let items = value
            .items
            .into_iter()
            .map(|item| {
                Ok(UploadAdmissionItemDto {
                    candidate: UploadCandidateDto::new(
                        item.candidate,
                        u32::from(item.empty_directory),
                    )?,
                    upload_id: item.upload_id.map(|id| id.0),
                    error_code: item.error_code,
                    empty_directory: item.empty_directory,
                })
            })
            .collect::<Result<_, DomainError>>()?;
        Ok(Self {
            request_id: value.request_id,
            items,
            accepted_count,
            rejected_count,
            expanded_file_count: value.expanded_file_count,
            empty_directory_count: value.empty_directory_count,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadReconcileOutcomeDto {
    Confirmed,
    Unknown,
    Failed,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadReconcileResultDto {
    pub upload_id: String,
    pub state: TransferState,
    pub remote_entry_id: Option<String>,
    pub outcome: UploadReconcileOutcomeDto,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TransferSnapshotDto {
    pub session_id: String,
    #[specta(type = Number)]
    pub revision: u64,
    pub tasks: Vec<TransferTaskDto>,
}

impl TryFrom<TransferSnapshot> for TransferSnapshotDto {
    type Error = DomainError;

    fn try_from(snapshot: TransferSnapshot) -> Result<Self, Self::Error> {
        Ok(Self {
            session_id: snapshot.session_id,
            revision: safe_integer(snapshot.revision)?,
            tasks: snapshot
                .tasks
                .into_iter()
                .map(TransferTaskDto::try_from)
                .collect::<Result<_, _>>()?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PartialFailureDto {
    entry_id: String,
    name: String,
    code: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EnqueueResultDto {
    accepted_transfer_ids: Vec<String>,
    snapshot: TransferSnapshotDto,
    partial_failures: Vec<PartialFailureDto>,
}

impl TryFrom<EnqueueOutcome> for EnqueueResultDto {
    type Error = DomainError;

    fn try_from(outcome: EnqueueOutcome) -> Result<Self, Self::Error> {
        Ok(Self {
            accepted_transfer_ids: outcome
                .accepted_transfer_ids
                .into_iter()
                .map(|id| id.0)
                .collect(),
            snapshot: outcome.snapshot.try_into()?,
            partial_failures: outcome
                .partial_failures
                .into_iter()
                .map(|failure| PartialFailureDto {
                    entry_id: failure.entry_id.0,
                    name: failure.name,
                    code: failure.code,
                })
                .collect(),
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ControlResultDto {
    snapshot: TransferSnapshotDto,
    #[specta(type = Number)]
    skipped_count: u64,
}

impl TryFrom<ControlOutcome> for ControlResultDto {
    type Error = DomainError;

    fn try_from(outcome: ControlOutcome) -> Result<Self, Self::Error> {
        Ok(Self {
            snapshot: outcome.snapshot.try_into()?,
            skipped_count: safe_integer(outcome.skipped_count)?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FailedFileDeleteDto {
    transfer_id: String,
    name: String,
    code: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoveResultDto {
    snapshot: TransferSnapshotDto,
    missing_local_file_names: Vec<String>,
    failed_file_deletes: Vec<FailedFileDeleteDto>,
}

impl TryFrom<RemoveOutcome> for RemoveResultDto {
    type Error = DomainError;

    fn try_from(outcome: RemoveOutcome) -> Result<Self, Self::Error> {
        Ok(Self {
            snapshot: outcome.snapshot.try_into()?,
            missing_local_file_names: outcome.missing_local_file_names,
            failed_file_deletes: outcome
                .failed_file_deletes
                .into_iter()
                .map(|failure| FailedFileDeleteDto {
                    transfer_id: failure.transfer_id.0,
                    name: failure.name,
                    code: failure.code,
                })
                .collect(),
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RevealStatusDto {
    Revealed,
    MissingOrReplaced,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RevealResultDto {
    status: RevealStatusDto,
    target_name: String,
}

impl From<RevealResult> for RevealResultDto {
    fn from(result: RevealResult) -> Self {
        Self {
            status: match result.status {
                RevealStatus::Revealed => RevealStatusDto::Revealed,
                RevealStatus::MissingOrReplaced => RevealStatusDto::MissingOrReplaced,
            },
            target_name: result.target_name,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TransferUpdateDto {
    Task { task: Box<TransferTaskDto> },
    Removed { transfer_id: String },
}

#[derive(Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TransferEventDto {
    Snapshot {
        session_id: String,
        #[specta(type = Number)]
        revision: u64,
        tasks: Vec<TransferTaskDto>,
    },
    Delta {
        session_id: String,
        #[specta(type = Number)]
        revision: u64,
        update: TransferUpdateDto,
    },
    ResyncRequired {
        session_id: String,
        #[specta(type = Number)]
        revision: u64,
    },
}

impl TryFrom<TransferEvent> for TransferEventDto {
    type Error = DomainError;

    fn try_from(event: TransferEvent) -> Result<Self, Self::Error> {
        Ok(match event {
            TransferEvent::Snapshot(snapshot) => Self::Snapshot {
                session_id: snapshot.session_id,
                revision: safe_integer(snapshot.revision)?,
                tasks: snapshot
                    .tasks
                    .into_iter()
                    .map(TransferTaskDto::try_from)
                    .collect::<Result<_, _>>()?,
            },
            TransferEvent::Delta {
                session_id,
                revision,
                update,
            } => Self::Delta {
                session_id,
                revision: safe_integer(revision)?,
                update: match update {
                    TransferUpdate::Task(view) => TransferUpdateDto::Task {
                        task: Box::new(view.try_into()?),
                    },
                    TransferUpdate::Removed(id) => TransferUpdateDto::Removed { transfer_id: id.0 },
                },
            },
            TransferEvent::ResyncRequired {
                session_id,
                revision,
            } => Self::ResyncRequired {
                session_id,
                revision: safe_integer(revision)?,
            },
        })
    }
}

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

#[derive(Deserialize, Serialize, Type)]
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
}

impl CloudAdmissionDto {
    pub fn new(index: u32, admission: mypikpak_domain::cloud::CloudAdmission) -> Self {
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

#[derive(Serialize, Type)]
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

#[derive(Serialize, Type)]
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
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PendingSubmissionDto {
    pub operation_id: String,
    pub line_index: u32,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloudListingDto {
    pub tasks: Vec<CloudTaskDto>,
    pub next_cursor: Option<String>,
    pub pending: Vec<PendingSubmissionDto>,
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
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloudRemoveResultDto {
    pub removed: bool,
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
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveListInputDto {
    pub expected_session_id: String,
    pub archive_file_id: String,
    #[serde(default)]
    pub inner_path: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntryDto {
    pub path: String,
    pub is_directory: bool,
    #[specta(type = Number)]
    pub size_bytes: u64,
    pub modified_at: Option<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveListingDto {
    pub archive_name: String,
    pub encrypted: bool,
    pub password_required: bool,
    pub entries: Vec<ArchiveEntryDto>,
    pub next_cursor: Option<String>,
}

impl TryFrom<mypikpak_core::cloud::ArchiveListing> for ArchiveListingDto {
    type Error = DomainError;

    fn try_from(listing: mypikpak_core::cloud::ArchiveListing) -> Result<Self, Self::Error> {
        Ok(Self {
            archive_name: listing.archive_name,
            encrypted: listing.encrypted,
            password_required: listing.encrypted,
            entries: listing
                .entries
                .into_iter()
                .map(|entry| {
                    Ok(ArchiveEntryDto {
                        path: entry.path,
                        is_directory: entry.is_directory,
                        size_bytes: safe_integer(entry.size_bytes)?,
                        modified_at: entry
                            .modified_at_unix_ms
                            .filter(|ms| *ms >= 0)
                            .map(|ms| rfc3339_utc(ms as u64))
                            .transpose()?,
                    })
                })
                .collect::<Result<_, DomainError>>()?,
            next_cursor: listing.next_cursor,
        })
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveIssueInputDto {
    pub expected_session_id: String,
    pub archive_file_id: String,
    pub target_folder_id: String,
    pub selected_paths: Vec<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveIssueDto {
    pub operation_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveStartInputDto {
    pub expected_session_id: String,
    pub operation_id: String,
    pub archive_file_id: String,
    pub target_folder_id: String,
    pub selected_paths: Vec<String>,
    #[serde(default)]
    pub password: Option<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveExtractStateDto {
    Extracting,
    Completed,
    FailedWrongPassword,
    FailedCorrupted,
    OutcomeUnknown,
}

impl From<mypikpak_domain::cloud::ArchiveExtractState> for ArchiveExtractStateDto {
    fn from(state: mypikpak_domain::cloud::ArchiveExtractState) -> Self {
        use mypikpak_domain::cloud::ArchiveExtractState;
        match state {
            ArchiveExtractState::Extracting => Self::Extracting,
            ArchiveExtractState::Completed => Self::Completed,
            ArchiveExtractState::FailedWrongPassword => Self::FailedWrongPassword,
            ArchiveExtractState::FailedCorrupted => Self::FailedCorrupted,
            ArchiveExtractState::OutcomeUnknown => Self::OutcomeUnknown,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExtractStartDto {
    pub operation_id: String,
    pub extract_id: Option<String>,
    pub state: ArchiveExtractStateDto,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveStatusInputDto {
    pub expected_session_id: String,
    pub operation_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExtractStatusDto {
    pub state: ArchiveExtractStateDto,
    pub completed_count: u32,
    pub total_count: u32,
    pub extract_id: Option<String>,
}

// ===== M7a: facets, search index, queries and history =====

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveListFacetInputDto {
    pub facet: DriveFacet,
    #[serde(default)]
    filter_category: Option<FilterCategory>,
    #[serde(default)]
    sort_field: Option<SortField>,
    #[serde(default)]
    sort_direction: Option<SortDirection>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub expected_session_id: String,
}

impl From<DriveListFacetInputDto> for DriveFacetQuery {
    fn from(value: DriveListFacetInputDto) -> Self {
        Self {
            facet: value.facet,
            filter_category: value.filter_category.unwrap_or_default(),
            sort_field: value.sort_field.unwrap_or_default(),
            sort_direction: value.sort_direction.unwrap_or_default(),
            cursor: value.cursor,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchQueryInputDto {
    pub keyword: String,
    #[serde(default)]
    pub filter: Option<SearchFilter>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchHistoryRemoveInputDto {
    pub keyword: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchSessionInputDto {
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchCoverageDto {
    pub source: CoverageSource,
    pub completeness: CoverageCompleteness,
    pub reason: Option<CoverageReason>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct TextRangeDto {
    #[specta(type = Number)]
    start: u32,
    #[specta(type = Number)]
    end: u32,
}

impl From<mypikpak_domain::search::TextRange> for TextRangeDto {
    fn from(value: mypikpak_domain::search::TextRange) -> Self {
        Self {
            start: value.start,
            end: value.end,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchHitDto {
    id: String,
    name: String,
    kind: EntryKind,
    category: EntryCategory,
    #[specta(type = Option<Number>)]
    size_bytes: Option<u64>,
    modified_at: Option<String>,
    starred: bool,
    parent_id: Option<String>,
    location_label: String,
    matched_ranges: Vec<TextRangeDto>,
}

impl TryFrom<SearchHit> for SearchHitDto {
    type Error = DomainError;

    fn try_from(hit: SearchHit) -> Result<Self, Self::Error> {
        Ok(Self {
            id: hit.entry.id,
            name: hit.entry.name,
            kind: hit.entry.kind,
            category: hit.entry.category,
            size_bytes: hit.entry.size_bytes.map(safe_integer).transpose()?,
            modified_at: hit.entry.modified_at,
            starred: hit.entry.starred,
            parent_id: hit.parent_id,
            location_label: hit.location_label,
            matched_ranges: hit
                .matched_ranges
                .into_iter()
                .map(TextRangeDto::from)
                .collect(),
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchPageDto {
    items: Vec<SearchHitDto>,
    next_cursor: Option<String>,
    coverage: SearchCoverageDto,
}

impl TryFrom<mypikpak_domain::search::SearchPage> for SearchPageDto {
    type Error = DomainError;

    fn try_from(page: mypikpak_domain::search::SearchPage) -> Result<Self, Self::Error> {
        Ok(Self {
            items: page
                .hits
                .into_iter()
                .map(SearchHitDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: page.next_cursor,
            coverage: SearchCoverageDto {
                source: page.coverage.source,
                completeness: page.coverage.completeness,
                reason: page.coverage.reason,
            },
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchIndexStatusDto {
    phase: SearchIndexPhase,
    #[specta(type = Option<Number>)]
    generation: Option<i64>,
    coverage: SearchCoverageDto,
    #[specta(type = Number)]
    scanned_directories: u64,
    #[specta(type = Number)]
    indexed_entries: u64,
    supported_filters: Vec<SearchFilter>,
    last_error: Option<String>,
}

impl From<SearchIndexState> for SearchIndexStatusDto {
    fn from(state: SearchIndexState) -> Self {
        Self {
            phase: state.phase,
            generation: state.generation,
            coverage: SearchCoverageDto {
                source: state.coverage.source,
                completeness: state.coverage.completeness,
                reason: state.coverage.reason,
            },
            scanned_directories: state.scanned_directories,
            indexed_entries: state.indexed_entries,
            supported_filters: state.supported_filters,
            last_error: state.last_error,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchKeywordsDto {
    pub keywords: Vec<String>,
}

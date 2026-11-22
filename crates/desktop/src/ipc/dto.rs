use super::error::IpcError;
use mypikpak_core::session::{LoginEvent, LoginStep, LogoutInput, Projection, SessionEvent};
use mypikpak_domain::capability::{
    CapabilityFamily, CatalogOperation, EvidenceLevel, Module, OperationId, Status, Surface,
};
use mypikpak_domain::drive::{
    DriveAncestor, DriveEntry, DriveEntryDetail, DriveListQuery, DrivePage, EntryCategory, EntryId,
    EntryKind, FilterCategory, FolderStats, SortDirection, SortField,
};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::session::{AttemptId, LoginAttemptOutcome, SessionPhase, SessionSnapshot};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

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

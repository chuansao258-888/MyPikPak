use super::error::IpcError;
use mypikpak_core::session::{LoginEvent, LoginStep, LogoutInput, Projection, SessionEvent};
use mypikpak_domain::capability::{
    CapabilityFamily, CatalogOperation, EvidenceLevel, Module, OperationId, Status, Surface,
};
use mypikpak_domain::session::{AttemptId, LoginAttemptOutcome, SessionPhase, SessionSnapshot};
use serde::{Deserialize, Serialize};
use specta::Type;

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

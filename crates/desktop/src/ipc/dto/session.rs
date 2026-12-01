use super::super::error::IpcError;
use mypikpak_core::session::{
    LoginEvent, LoginStep, LogoutInput, Projection, SessionEvent, SignedOutReason,
};
use mypikpak_domain::{
    error::DomainError,
    session::{
        AttemptId, LoginAttemptOutcome, LoginMethod, OAuthProvider, SessionPhase, SessionSnapshot,
    },
};
use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SignedOutReasonDto {
    ExplicitLogout,
}

impl From<SignedOutReason> for SignedOutReasonDto {
    fn from(value: SignedOutReason) -> Self {
        match value {
            SignedOutReason::ExplicitLogout => Self::ExplicitLogout,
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
    restore_retrying: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    logout_failure: Option<LogoutFailureDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    signed_out_reason: Option<SignedOutReasonDto>,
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
            restore_retrying: value.restore_retrying,
            logout_failure: value.logout_failure.map(|failure| LogoutFailureDto {
                error: failure.error.into(),
                revision: failure.revision,
            }),
            signed_out_reason: value.signed_out_reason.map(Into::into),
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
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SessionLoginMethodInput {
    Provider { provider: OAuthProvider },
    Password { username: String, password: String },
    PhoneCode { phone: String },
    QrCode,
}

impl From<SessionLoginMethodInput> for LoginMethod {
    fn from(value: SessionLoginMethodInput) -> Self {
        match value {
            SessionLoginMethodInput::Provider { provider } => Self::Provider(provider),
            SessionLoginMethodInput::Password { username, password } => {
                Self::Password { username, password }
            }
            SessionLoginMethodInput::PhoneCode { phone } => Self::PhoneCode { phone },
            SessionLoginMethodInput::QrCode => Self::QrCode,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionStartInput {
    pub method: SessionLoginMethodInput,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionSubmitLoginCodeInput {
    pub attempt_id: String,
    pub code: String,
}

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
    CodeSent {
        attempt_id: String,
        seq: u32,
    },
    QrReady {
        attempt_id: String,
        seq: u32,
        svg: String,
        expires_in_secs: u32,
    },
    WaitingScan {
        attempt_id: String,
        seq: u32,
    },
    QrScanned {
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

impl LoginAttemptEvent {
    /// `render_qr` is injected from `wiring` (the only desktop layer allowed to
    /// reach `platform::qr`); a render failure fails the conversion so the
    /// command settles the attempt with a clear error instead of emitting an
    /// empty SVG (LGN-05 degradation).
    pub(crate) fn from_login(
        value: LoginEvent,
        render_qr: fn(&str) -> Result<String, ()>,
    ) -> Result<Self, IpcError> {
        let attempt_id = value.attempt_id.0;
        let seq = value.seq;
        Ok(match value.step {
            LoginStep::WaitingBrowser => Self::WaitingBrowser { attempt_id, seq },
            LoginStep::WaitingCode => Self::CodeSent { attempt_id, seq },
            LoginStep::QrReady {
                url,
                expires_in_secs,
            } => Self::QrReady {
                attempt_id,
                seq,
                // Specta forbids 64-bit numbers in TS; seconds fit u32 anyway.
                expires_in_secs: expires_in_secs.try_into().unwrap_or(u32::MAX),
                svg: render_qr(&url).map_err(|_| IpcError::from(DomainError::LaunchFailed))?,
            },
            LoginStep::WaitingScan => Self::WaitingScan { attempt_id, seq },
            LoginStep::QrScanned => Self::QrScanned { attempt_id, seq },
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
        })
    }
}

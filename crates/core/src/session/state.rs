use std::collections::HashMap;

use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, AttemptId, LoginAttemptOutcome, SessionPhase, SessionSnapshot},
};
use tokio::sync::{mpsc, watch};

use super::ports::StoredCredential;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignedOutReason {
    ExplicitLogout,
}

#[derive(Clone, Debug)]
pub struct Projection {
    pub phase: SessionPhase,
    pub session: Option<SessionSnapshot>,
    pub revision: u32,
    pub restore_retrying: bool,
    pub logout_failure: Option<LogoutFailure>,
    pub signed_out_reason: Option<SignedOutReason>,
}

#[derive(Clone, Debug)]
pub struct LogoutFailure {
    pub error: DomainError,
    pub revision: u32,
}

#[derive(Clone, Debug)]
pub struct SessionEvent {
    pub snapshot: bool,
    pub projection: Projection,
}

#[derive(Debug)]
pub enum LoginStep {
    WaitingBrowser,
    WaitingCode,
    QrReady { url: String, expires_in_secs: u64 },
    WaitingScan,
    QrScanned,
    Verifying,
    Settled(LoginAttemptOutcome),
}

#[derive(Debug)]
pub struct LoginEvent {
    pub attempt_id: AttemptId,
    pub seq: u32,
    pub step: LoginStep,
}

pub struct StartedLogin {
    pub attempt_id: AttemptId,
    pub events: mpsc::UnboundedReceiver<LoginEvent>,
}

pub(super) struct Attempt {
    pub id: AttemptId,
    pub epoch: u64,
    pub seq: u32,
    pub sender: mpsc::UnboundedSender<LoginEvent>,
    /// LGN-05: set when the attempt is revoked, so a device-poll sleep ends
    /// immediately instead of running to the next server interval.
    pub cancel: watch::Sender<bool>,
}

impl Attempt {
    pub fn send(&mut self, step: LoginStep) {
        self.seq += 1;
        let _ = self.sender.send(LoginEvent {
            attempt_id: self.id.clone(),
            seq: self.seq,
            step,
        });
    }
}

pub(super) struct ActiveSession {
    pub snapshot: SessionSnapshot,
    pub credential: StoredCredential,
}

pub(super) struct Cleanup {
    pub epoch: u64,
    pub scope: AccountScope,
    pub failure: Option<LogoutFailure>,
    pub protected: bool,
    pub explicit_logout: bool,
}

pub(super) type RefreshResult = Result<(), DomainError>;
pub(super) type RefreshSender = watch::Sender<Option<RefreshResult>>;
pub(super) type RestoreGateSender = watch::Sender<Option<Result<(), DomainError>>>;

#[derive(Default)]
pub(super) struct State {
    pub phase: SessionPhase,
    pub revision: u32,
    pub epoch: u64,
    pub identity: u64,
    pub attempt: Option<Attempt>,
    pub active: Option<ActiveSession>,
    pub saving: Option<AccountScope>,
    pub cleanup: Option<Cleanup>,
    pub signed_out_reason: Option<SignedOutReason>,
    pub refresh: Option<RefreshSender>,
    pub restore_retrying: bool,
    pub restore_gate: Option<RestoreGateSender>,
    pub subscribers: HashMap<u64, mpsc::UnboundedSender<SessionEvent>>,
}

impl State {
    pub fn can_restore(&self, epoch: u64) -> bool {
        self.epoch == epoch
            && matches!(
                self.phase,
                SessionPhase::SignedOut | SessionPhase::Restoring
            )
            && self.cleanup.is_none()
    }

    pub fn projection(&self) -> Projection {
        Projection {
            phase: self.phase,
            session: self.active.as_ref().map(|session| session.snapshot.clone()),
            revision: self.revision,
            restore_retrying: self.restore_retrying,
            logout_failure: self
                .cleanup
                .as_ref()
                .and_then(|cleanup| cleanup.failure.clone()),
            signed_out_reason: self.signed_out_reason,
        }
    }

    pub fn publish(&mut self) {
        self.revision += 1;
        let event = SessionEvent {
            snapshot: false,
            projection: self.projection(),
        };
        self.subscribers
            .retain(|_, sink| sink.send(event.clone()).is_ok());
    }

    pub fn is_attempt(&self, id: &AttemptId, epoch: u64) -> bool {
        self.epoch == epoch
            && self
                .attempt
                .as_ref()
                .is_some_and(|attempt| attempt.id == *id)
    }

    pub fn is_session(&self, id: &str, epoch: u64) -> bool {
        self.epoch == epoch
            && self
                .active
                .as_ref()
                .is_some_and(|active| active.snapshot.session_id == id)
    }

    pub fn start_restoring(
        &mut self,
        instance: &str,
        credential: StoredCredential,
    ) -> SessionSnapshot {
        self.identity += 1;
        let snapshot = SessionSnapshot {
            session_id: format!("{instance}-{}", self.identity),
            account_scope: credential.account_scope.clone(),
            account_label: credential.account_label.clone(),
        };
        self.active = Some(ActiveSession {
            snapshot: snapshot.clone(),
            credential,
        });
        self.signed_out_reason = None;
        self.restore_retrying = false;
        let (gate_tx, _) = watch::channel(None);
        self.restore_gate = Some(gate_tx);
        self.phase = SessionPhase::Restoring;
        self.publish();
        snapshot
    }

    pub fn finish_restore(&mut self, credential: StoredCredential) -> Option<SessionSnapshot> {
        let active = self.active.as_mut()?;
        active.snapshot.account_label = credential.account_label.clone();
        active.credential = credential;
        let snapshot = active.snapshot.clone();
        self.signed_out_reason = None;
        self.restore_retrying = false;
        self.phase = SessionPhase::Authenticated;
        if let Some(gate) = self.restore_gate.take() {
            gate.send_replace(Some(Ok(())));
        }
        self.publish();
        Some(snapshot)
    }

    pub fn authenticate(
        &mut self,
        instance: &str,
        credential: StoredCredential,
    ) -> SessionSnapshot {
        self.identity += 1;
        let snapshot = SessionSnapshot {
            session_id: format!("{instance}-{}", self.identity),
            account_scope: credential.account_scope.clone(),
            account_label: credential.account_label.clone(),
        };
        self.active = Some(ActiveSession {
            snapshot: snapshot.clone(),
            credential,
        });
        self.signed_out_reason = None;
        self.restore_retrying = false;
        if let Some(gate) = self.restore_gate.take() {
            gate.send_replace(Some(Ok(())));
        }
        self.phase = SessionPhase::Authenticated;
        self.publish();
        snapshot
    }

    pub fn revoke_memory(&mut self, cleanup: Option<AccountScope>) -> Option<AttemptId> {
        self.revoke_memory_with_gate_error(cleanup, DomainError::SessionChanged)
    }

    pub fn revoke_memory_with_gate_error(
        &mut self,
        cleanup: Option<AccountScope>,
        gate_error: DomainError,
    ) -> Option<AttemptId> {
        self.epoch += 1;
        self.active = None;
        self.refresh = None;
        self.restore_retrying = false;
        if let Some(gate) = self.restore_gate.take() {
            gate.send_replace(Some(Err(gate_error)));
        }
        let attempt = self.attempt.take().map(|mut attempt| {
            attempt.cancel.send_replace(true);
            attempt.send(LoginStep::Settled(LoginAttemptOutcome::Failed(
                DomainError::Cancelled,
            )));
            attempt.id
        });
        if let Some(pending) = &mut self.cleanup {
            pending.epoch = self.epoch;
        } else if let Some(scope) = cleanup {
            self.cleanup = Some(Cleanup {
                epoch: self.epoch,
                scope,
                failure: None,
                protected: false,
                explicit_logout: false,
            });
        }
        self.phase = SessionPhase::SignedOut;
        self.publish();
        attempt
    }
}

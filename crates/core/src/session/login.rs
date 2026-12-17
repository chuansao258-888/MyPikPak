//! Login attempt lifecycle: start, run, advance, completion and cancellation.

use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    session::{AttemptId, LoginAttemptOutcome, LoginMethod, OAuthProvider, SessionPhase},
};
use tokio::sync::{mpsc, watch};

use crate::session::{
    ports::StoredCredential,
    state::StartedLogin,
    state::{Attempt, LoginStep, State},
    views::CleanupMode,
};

use crate::session::service::SessionService;

impl SessionService {
    pub async fn start_login(self: &Arc<Self>) -> Result<StartedLogin, DomainError> {
        let _ = self.initialized().await;
        self.auth_remote()?;
        let mut state = self.state();
        if state
            .cleanup
            .as_ref()
            .is_some_and(|pending| !pending.protected || pending.failure.is_some())
        {
            return Err(DomainError::StorageFailed);
        }
        if state.active.is_some() || state.attempt.is_some() {
            return Err(DomainError::RequestConflict);
        }
        state.identity += 1;
        let attempt_id = AttemptId(format!("{}-{}", self.instance, state.identity));
        let (sender, events) = mpsc::unbounded_channel();
        let (cancel, _) = watch::channel(false);
        state.attempt = Some(Attempt {
            id: attempt_id.clone(),
            epoch: state.epoch,
            seq: 0,
            sender,
            cancel,
        });
        state.phase = SessionPhase::Launching;
        state.publish();
        Ok(StartedLogin { attempt_id, events })
    }

    pub async fn start_login_with_method(
        self: &Arc<Self>,
        method: LoginMethod,
    ) -> Result<StartedLogin, DomainError> {
        let started = self.start_login().await?;
        let service = Arc::clone(self);
        let id = started.attempt_id.clone();
        self.tasks.spawn(
            "session.login",
            crate::shared::tasks::TaskScope::Global,
            async move {
                match method {
                    LoginMethod::Provider(provider) => {
                        service.run_provider_login(&id, provider).await
                    }
                    LoginMethod::Password { username, password } => {
                        service.run_password_login(&id, &username, &password).await
                    }
                    LoginMethod::PhoneCode { phone } => service.run_phone_start(&id, &phone).await,
                    LoginMethod::QrCode => service.run_device_login(&id).await,
                }
            },
        );
        Ok(started)
    }

    pub async fn run_login(&self, id: &AttemptId) {
        self.run_provider_login(id, OAuthProvider::Google).await;
    }

    pub async fn run_provider_login(&self, id: &AttemptId, provider: OAuthProvider) {
        let epoch = {
            let state = self.state();
            let Some(attempt) = state.attempt.as_ref().filter(|attempt| attempt.id == *id) else {
                return;
            };
            attempt.epoch
        };
        let Ok(remote) = self.auth_remote() else {
            return;
        };
        let ticket = match remote.begin_provider_login(id, provider).await {
            Ok(ticket) => ticket,
            Err(error) => {
                let mut state = self.state();
                if state.is_attempt(id, epoch) {
                    Self::fail_attempt(&mut state, error);
                }
                return;
            }
        };
        if !self.advance(
            id,
            epoch,
            SessionPhase::WaitingBrowser,
            LoginStep::WaitingBrowser,
        ) {
            return;
        }
        ticket.browser_return.await;
        if !self.advance_to_verifying(id, epoch) {
            return;
        }
        let verified = remote.verify_login(id).await;
        self.complete_login_attempt(id, epoch, verified).await;
    }

    pub(in crate::session) fn advance_to_verifying(&self, id: &AttemptId, epoch: u64) -> bool {
        self.advance(id, epoch, SessionPhase::Verifying, LoginStep::Verifying)
    }

    pub(in crate::session) fn advance(
        &self,
        id: &AttemptId,
        epoch: u64,
        phase: SessionPhase,
        step: LoginStep,
    ) -> bool {
        let mut state = self.state();
        if !state.is_attempt(id, epoch) {
            return false;
        }
        state.phase = phase;
        state.publish();
        let Some(attempt) = state.attempt.as_mut() else {
            return false;
        };
        attempt.send(step);
        true
    }

    pub(in crate::session) async fn complete_login_attempt(
        &self,
        id: &AttemptId,
        epoch: u64,
        verified: Result<StoredCredential, DomainError>,
    ) {
        let _store = self.store_mutations.lock().await;
        let credential = {
            let mut state = self.state();
            if !state.is_attempt(id, epoch) {
                return;
            }
            match verified {
                Ok(credential) => credential,
                Err(error) => {
                    Self::fail_attempt(&mut state, error);
                    return;
                }
            }
        };
        let cleanup = self.clear_before_save_locked(epoch).await;
        {
            let mut state = self.state();
            if !state.is_attempt(id, epoch) {
                return;
            }
            if cleanup.is_err() {
                Self::fail_attempt(&mut state, DomainError::StorageFailed);
                return;
            }
            state.saving = Some(credential.account_scope.clone());
        }
        let saved = self.store.save(&credential).await;
        let compensation = {
            let mut state = self.state();
            state.saving = None;
            if state.is_attempt(id, epoch) {
                match saved {
                    Ok(()) => {
                        let snapshot = state.authenticate(&self.instance, credential);
                        if let Some(mut attempt) = state.attempt.take() {
                            attempt.send(LoginStep::Settled(LoginAttemptOutcome::Authenticated(
                                snapshot,
                            )));
                        }
                    }
                    Err(_) => Self::fail_attempt(&mut state, DomainError::StorageFailed),
                }
                return;
            }
            state.cleanup.as_ref().map(|cleanup| cleanup.epoch)
        };
        if let Some(epoch) = compensation {
            let _ = self.cleanup_locked(epoch, CleanupMode::Logout(None)).await;
        }
    }

    pub(in crate::session) fn fail_attempt(state: &mut State, error: DomainError) {
        state.phase = SessionPhase::Failed;
        state.publish();
        if let Some(mut attempt) = state.attempt.take() {
            attempt.send(LoginStep::Settled(LoginAttemptOutcome::Failed(error)));
        }
    }

    pub async fn cancel_login(self: &Arc<Self>, id: &AttemptId) -> Result<(), DomainError> {
        let _ = self.initialized().await;
        {
            let mut state = self.state();
            if !state.is_attempt(id, state.epoch) {
                return Err(DomainError::SessionChanged);
            }
            let cleanup = state.saving.clone();
            state.revoke_memory(cleanup);
        }
        self.cancel_remote(id).await;
        Ok(())
    }

    pub(in crate::session) async fn cancel_remote(&self, id: &AttemptId) {
        if let Ok(remote) = self.auth_remote() {
            let _ = remote.cancel_login(id).await;
        }
    }
}

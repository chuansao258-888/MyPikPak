mod ports;
mod state;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, AttemptId, LoginAttemptOutcome, SessionPhase},
};
use tokio::sync::{Mutex as AsyncMutex, mpsc, watch};

pub use ports::{
    AuthLaunchTicket, AuthRemote, CredentialStore, PortFuture, PortResult, StoredCredential,
    VerifiedAccountTokens,
};
use state::{Attempt, RefreshResult, RefreshSender, State};
pub use state::{LoginEvent, LoginStep, LogoutFailure, Projection, SessionEvent, StartedLogin};

use crate::capability::CapabilityService;

pub const LOGIN_OPERATION: &str = "auth.session.login";
const CREDENTIAL_SLOT: &str = "MyPikPak.Rust.v1";

type InitResult = Result<(), (u32, DomainError)>;

#[derive(Clone, Copy)]
enum CleanupMode {
    Startup,
    Logout(Option<u32>),
    BeforeSave,
}

#[derive(Default)]
pub struct LogoutInput {
    pub expected_session_id: Option<String>,
    pub attempt_id: Option<AttemptId>,
    pub retry_revision: Option<u32>,
}

pub struct SessionSubscription {
    key: u64,
    state: Arc<Mutex<State>>,
    receiver: mpsc::UnboundedReceiver<SessionEvent>,
}

impl SessionSubscription {
    pub async fn recv(&mut self) -> Option<SessionEvent> {
        self.receiver.recv().await
    }
}

impl Drop for SessionSubscription {
    fn drop(&mut self) {
        self.state.lock().unwrap().subscribers.remove(&self.key);
    }
}

pub struct SessionService {
    instance: String,
    capability: Arc<CapabilityService>,
    remote: Option<Arc<dyn AuthRemote>>,
    store: Arc<dyn CredentialStore>,
    state: Arc<Mutex<State>>,
    initialization: OnceLock<watch::Receiver<Option<InitResult>>>,
    store_mutations: AsyncMutex<()>,
}

impl SessionService {
    pub fn new(
        instance: String,
        capability: Arc<CapabilityService>,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
    ) -> Self {
        Self {
            instance,
            capability,
            remote,
            store,
            state: Default::default(),
            initialization: OnceLock::new(),
            store_mutations: AsyncMutex::new(()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Runs a short, synchronous read against an authenticated commit.
    pub(crate) fn with_committed_account<T>(
        &self,
        expected_id: &str,
        expected_epoch: Option<u64>,
        read: impl FnOnce(u64, &AccountScope) -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        let state = self.state();
        let active = state.active.as_ref().ok_or(DomainError::SessionChanged)?;
        if state.phase != SessionPhase::Authenticated
            || active.snapshot.session_id != expected_id
            || expected_epoch.is_some_and(|epoch| state.epoch != epoch)
        {
            return Err(DomainError::SessionChanged);
        }
        read(state.epoch, &active.snapshot.account_scope)
    }

    fn auth_remote(&self) -> Result<&dyn AuthRemote, DomainError> {
        self.capability.require_enabled(LOGIN_OPERATION)?;
        self.remote
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)
    }

    async fn initialized(self: &Arc<Self>) -> InitResult {
        let mut pending = self
            .initialization
            .get_or_init(|| {
                let (done, pending) = watch::channel(None);
                let service = Arc::clone(self);
                // The initialization belongs to the service even when the first caller disappears.
                tokio::spawn(async move {
                    let result = service
                        .initialize()
                        .await
                        .map_err(|error| (service.state().revision, error));
                    done.send_replace(Some(result));
                });
                pending
            })
            .clone();
        *pending
            .wait_for(Option::is_some)
            .await
            .expect("initialization task closed")
            .as_ref()
            .unwrap()
    }

    async fn initialize(&self) -> Result<(), DomainError> {
        let epoch = self.state().epoch;
        if let Some(scope) = self.store.read_revocation().await? {
            return self.initialize_cleanup(epoch, scope, true).await;
        }
        let Some(credential) = self.store.load().await? else {
            return Ok(());
        };
        let Ok(remote) = self.auth_remote() else {
            return Ok(());
        };
        match remote
            .refresh_tokens(&credential.account_scope, &credential.refresh_token)
            .await
        {
            Ok(verified) if verified.account_scope == credential.account_scope => {
                self.commit_restore(epoch, verified).await
            }
            Ok(_) | Err(DomainError::AuthDenied | DomainError::AuthExpired) => {
                self.initialize_cleanup(epoch, credential.account_scope, false)
                    .await
            }
            Err(error) => Err(error),
        }
    }

    async fn commit_restore(
        &self,
        epoch: u64,
        verified: StoredCredential,
    ) -> Result<(), DomainError> {
        let _store = self.store_mutations.lock().await;
        {
            let mut state = self.state();
            if !state.can_restore(epoch) {
                return Ok(());
            }
            state.saving = Some(verified.account_scope.clone());
        }
        let saved = self.store.save(&verified).await;
        let compensation = {
            let mut state = self.state();
            state.saving = None;
            if state.can_restore(epoch) {
                saved.map_err(|_| DomainError::StorageFailed)?;
                state.authenticate(&self.instance, verified);
                return Ok(());
            }
            state.cleanup.as_ref().map(|cleanup| cleanup.epoch)
        };
        if let Some(epoch) = compensation {
            let _ = self.cleanup_locked(epoch, CleanupMode::Logout(None)).await;
        }
        Ok(())
    }

    async fn initialize_cleanup(
        &self,
        epoch: u64,
        scope: AccountScope,
        marked: bool,
    ) -> Result<(), DomainError> {
        {
            let mut state = self.state();
            if state.epoch != epoch {
                return Ok(());
            }
            state.revoke_memory(Some(scope));
            state.cleanup.as_mut().unwrap().protected = marked;
        }
        self.cleanup(epoch + 1, CleanupMode::Startup).await
    }

    pub async fn restore_or_get_session(self: &Arc<Self>) -> Result<Projection, DomainError> {
        let initialized = self.initialized().await;
        let projection = self.state().projection();
        if let Err((revision, error)) = initialized
            && projection.revision == revision
        {
            return Err(error);
        }
        Ok(projection)
    }

    pub async fn subscribe(self: &Arc<Self>) -> SessionSubscription {
        let _ = self.initialized().await;
        self.observe_commits()
    }

    pub fn observe_commits(&self) -> SessionSubscription {
        let mut state = self.state();
        state.identity += 1;
        let key = state.identity;
        let (sink, receiver) = mpsc::unbounded_channel();
        sink.send(SessionEvent {
            snapshot: true,
            projection: state.projection(),
        })
        .unwrap();
        state.subscribers.insert(key, sink);
        SessionSubscription {
            key,
            state: Arc::clone(&self.state),
            receiver,
        }
    }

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
        state.attempt = Some(Attempt {
            id: attempt_id.clone(),
            epoch: state.epoch,
            seq: 0,
            sender,
        });
        state.phase = SessionPhase::Launching;
        state.publish();
        Ok(StartedLogin { attempt_id, events })
    }

    pub async fn run_login(&self, id: &AttemptId) {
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
        let ticket = match remote.begin_login(id).await {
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

    fn advance_to_verifying(&self, id: &AttemptId, epoch: u64) -> bool {
        self.advance(id, epoch, SessionPhase::Verifying, LoginStep::Verifying)
    }

    fn advance(&self, id: &AttemptId, epoch: u64, phase: SessionPhase, step: LoginStep) -> bool {
        let mut state = self.state();
        if !state.is_attempt(id, epoch) {
            return false;
        }
        state.phase = phase;
        state.publish();
        state.attempt.as_mut().unwrap().send(step);
        true
    }

    async fn complete_login_attempt(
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
                        state.attempt.take().unwrap().send(LoginStep::Settled(
                            LoginAttemptOutcome::Authenticated(snapshot),
                        ));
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

    fn fail_attempt(state: &mut State, error: DomainError) {
        state.phase = SessionPhase::Failed;
        state.publish();
        state
            .attempt
            .take()
            .unwrap()
            .send(LoginStep::Settled(LoginAttemptOutcome::Failed(error)));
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

    async fn cancel_remote(&self, id: &AttemptId) {
        if let Ok(remote) = self.auth_remote() {
            let _ = remote.cancel_login(id).await;
        }
    }

    pub async fn logout(self: &Arc<Self>, input: LogoutInput) -> Result<(), DomainError> {
        let _ = self.initialized().await;
        let (epoch, attempt, retry) = {
            let mut state = self.state();
            if let Some(revision) = input.retry_revision {
                if input.expected_session_id.is_some() || input.attempt_id.is_some() {
                    return Err(DomainError::InvalidInput);
                }
                let cleanup = state
                    .cleanup
                    .as_ref()
                    .filter(|cleanup| {
                        cleanup
                            .failure
                            .as_ref()
                            .is_some_and(|failure| failure.revision == revision)
                    })
                    .ok_or(DomainError::SessionChanged)?;
                (cleanup.epoch, None, Some(revision))
            } else {
                let scope = Self::logout_scope(&state, input)?;
                let attempt = state.revoke_memory(Some(scope));
                (state.epoch, attempt, None)
            }
        };
        if let Some(attempt) = attempt {
            let service = Arc::clone(self);
            tokio::spawn(async move {
                service.cancel_remote(&attempt).await;
            });
        }
        let service = Arc::clone(self);
        tokio::spawn(async move { service.cleanup(epoch, CleanupMode::Logout(retry)).await })
            .await
            .expect("logout cleanup task failed")
    }

    fn logout_scope(state: &State, input: LogoutInput) -> Result<AccountScope, DomainError> {
        if input.expected_session_id.is_some() && input.attempt_id.is_some() {
            return Err(DomainError::InvalidInput);
        }
        if let Some(active) = &state.active {
            let id = input
                .expected_session_id
                .ok_or(if input.attempt_id.is_some() {
                    DomainError::SessionChanged
                } else {
                    DomainError::InvalidInput
                })?;
            if id != active.snapshot.session_id {
                return Err(DomainError::SessionChanged);
            }
            return Ok(active.snapshot.account_scope.clone());
        }
        if let Some(attempt) = &state.attempt {
            if input
                .attempt_id
                .ok_or(if input.expected_session_id.is_some() {
                    DomainError::SessionChanged
                } else {
                    DomainError::InvalidInput
                })?
                != attempt.id
            {
                return Err(DomainError::SessionChanged);
            }
            return Ok(state
                .saving
                .clone()
                .unwrap_or_else(|| CREDENTIAL_SLOT.into()));
        }
        if input.expected_session_id.is_some() || input.attempt_id.is_some() {
            return Err(DomainError::SessionChanged);
        }
        if state.cleanup.is_some() {
            return Err(DomainError::StorageFailed);
        }
        Ok(CREDENTIAL_SLOT.into())
    }

    async fn cleanup(&self, epoch: u64, mode: CleanupMode) -> Result<(), DomainError> {
        let _store = self.store_mutations.lock().await;
        self.cleanup_locked(epoch, mode).await
    }

    async fn clear_before_save_locked(&self, epoch: u64) -> Result<(), DomainError> {
        if self.state().cleanup.is_none() {
            return Ok(());
        }
        self.cleanup_locked(epoch, CleanupMode::BeforeSave).await
    }

    async fn cleanup_locked(&self, epoch: u64, mode: CleanupMode) -> Result<(), DomainError> {
        let retry = match mode {
            CleanupMode::Logout(revision) => revision,
            _ => None,
        };
        let (scope, protected) = {
            let state = self.state();
            if state.epoch != epoch {
                return Err(DomainError::SessionChanged);
            }
            let Some(cleanup) = &state.cleanup else {
                return if retry.is_some() {
                    Err(DomainError::SessionChanged)
                } else {
                    Ok(())
                };
            };
            let failure = cleanup.failure.as_ref().map(|failure| failure.revision);
            if retry != failure {
                return Err(if retry.is_some() {
                    DomainError::SessionChanged
                } else {
                    DomainError::StorageFailed
                });
            }
            (cleanup.scope.clone(), cleanup.protected)
        };
        let (cleared, deferred, protected) = match self.store.clear().await {
            Ok(()) => (
                self.store.remove_revocation().await.is_ok(),
                false,
                protected,
            ),
            Err(_) => {
                let protected = protected || self.store.write_revocation(&scope).await.is_ok();
                (false, protected, protected)
            }
        };
        let mut state = self.state();
        if state.epoch != epoch {
            return Err(DomainError::SessionChanged);
        }
        if cleared {
            state.cleanup = None;
            state.publish();
            return Ok(());
        }
        let revision = state.revision + 1;
        let cleanup = state.cleanup.as_mut().unwrap();
        cleanup.protected = protected;
        let notice = !deferred || matches!(mode, CleanupMode::Startup);
        cleanup.failure = notice.then_some(LogoutFailure {
            error: DomainError::StorageFailed,
            revision,
        });
        state.publish();
        if deferred && matches!(mode, CleanupMode::Logout(_)) {
            Ok(())
        } else {
            Err(DomainError::StorageFailed)
        }
    }

    pub async fn refresh_active_session(self: &Arc<Self>, session_id: &str) -> RefreshResult {
        let _ = self.initialized().await;
        let mut result = {
            let mut state = self.state();
            if !state.is_session(session_id, state.epoch) {
                return Err(DomainError::SessionChanged);
            }
            if let Some(pending) = &state.refresh {
                pending.subscribe()
            } else {
                let (done, pending) = watch::channel(None);
                state.refresh = Some(done.clone());
                let credential = state.active.as_ref().unwrap().credential.clone();
                let epoch = state.epoch;
                let id = session_id.to_owned();
                let service = Arc::clone(self);
                tokio::spawn(async move {
                    service.run_refresh(id, epoch, credential, done).await;
                });
                pending
            }
        };
        *result
            .wait_for(Option::is_some)
            .await
            .expect("refresh task closed")
            .as_ref()
            .unwrap()
    }

    async fn run_refresh(
        &self,
        id: String,
        epoch: u64,
        current: StoredCredential,
        done: RefreshSender,
    ) {
        let result = match self.auth_remote() {
            Ok(remote) => {
                let refreshed = remote
                    .refresh_tokens(&current.account_scope, &current.refresh_token)
                    .await;
                self.commit_refresh(&id, epoch, refreshed).await
            }
            Err(error) => Err(error),
        };
        let mut state = self.state();
        done.send_replace(Some(result));
        if state.is_session(&id, epoch) {
            state.refresh = None;
        }
    }

    async fn commit_refresh(
        &self,
        id: &str,
        epoch: u64,
        result: Result<StoredCredential, DomainError>,
    ) -> RefreshResult {
        let _store = self.store_mutations.lock().await;
        let write = {
            let mut state = self.state();
            if !state.is_session(id, epoch) {
                return Err(DomainError::SessionChanged);
            }
            let scope = state
                .active
                .as_ref()
                .unwrap()
                .snapshot
                .account_scope
                .clone();
            match result {
                Ok(credential) if credential.account_scope == scope => Ok(credential),
                invalid @ (Ok(_) | Err(DomainError::AuthDenied | DomainError::AuthExpired)) => {
                    state.revoke_memory(Some(scope));
                    Err(invalid.err().unwrap_or(DomainError::AuthExpired))
                }
                Err(error) => return Err(error),
            }
        };
        let credential = match write {
            Ok(credential) => credential,
            Err(error) => {
                return self
                    .cleanup_locked(epoch + 1, CleanupMode::Logout(None))
                    .await
                    .and(Err(error));
            }
        };
        self.clear_before_save_locked(epoch).await?;
        {
            let mut state = self.state();
            if !state.is_session(id, epoch) {
                return Err(DomainError::SessionChanged);
            }
            state.saving = Some(credential.account_scope.clone());
        }
        let saved = self.store.save(&credential).await;
        let compensation = {
            let mut state = self.state();
            state.saving = None;
            if state.is_session(id, epoch) {
                saved.map_err(|_| DomainError::StorageFailed)?;
                state.active.as_mut().unwrap().credential = credential;
                return Ok(());
            }
            state.cleanup.as_ref().map(|cleanup| cleanup.epoch)
        };
        if let Some(epoch) = compensation {
            let _ = self.cleanup_locked(epoch, CleanupMode::Logout(None)).await;
        }
        Err(DomainError::SessionChanged)
    }
}

//! SessionService composition root: state access, initialization and refresh.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, SessionPhase},
};
use tokio::sync::{Mutex as AsyncMutex, mpsc, watch};

use crate::capability::CapabilityService;

pub(in crate::session) type InitResult = Result<(), (u32, DomainError)>;

use crate::session::{
    LOGIN_OPERATION,
    ports::{AuthRemote, CredentialStore, StoredCredential},
    state::{Projection, RefreshResult, RefreshSender, SessionEvent, State},
    views::{CleanupMode, SessionSubscription},
};

/// QR-D2: receives the name of each start-up stage as it completes.
pub type StartupStageSink = Arc<dyn Fn(&'static str) + Send + Sync>;

pub struct SessionService {
    pub(in crate::session) instance: String,
    pub(in crate::session) capability: Arc<CapabilityService>,
    pub(in crate::session) remote: Option<Arc<dyn AuthRemote>>,
    pub(in crate::session) store: Arc<dyn CredentialStore>,
    pub(in crate::session) state: Arc<Mutex<State>>,
    pub(in crate::session) initialization: OnceLock<watch::Receiver<Option<InitResult>>>,
    pub(in crate::session) store_mutations: AsyncMutex<()>,
    pub(in crate::session) tasks: crate::shared::tasks::TaskRegistry,
    startup_stage_sink: Mutex<Option<StartupStageSink>>,
}

impl crate::shared::tasks::WithTasks for SessionService {
    fn task_registry_mut(&mut self) -> &mut crate::shared::tasks::TaskRegistry {
        &mut self.tasks
    }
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
            tasks: crate::shared::tasks::TaskRegistry::default(),
            startup_stage_sink: Mutex::new(None),
        }
    }

    /// QR-D2: desktop installs the startup-stage logger before restoring.
    pub fn set_startup_stage_sink(&self, sink: StartupStageSink) {
        *self
            .startup_stage_sink
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(sink);
    }

    fn report_startup_stage(&self, stage: &'static str) {
        let sink = self
            .startup_stage_sink
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(sink) = sink {
            sink(stage);
        }
    }

    pub(in crate::session) fn state(&self) -> MutexGuard<'_, State> {
        crate::shared::sync::lock(&self.state)
    }

    /// Account of the currently committed session, if any.
    pub fn current_account(&self) -> Option<String> {
        let state = self.state();
        state
            .active
            .as_ref()
            .map(|active| active.snapshot.account_scope.clone())
    }

    /// Runs a short, synchronous read against an authenticated commit.
    pub fn committed_account(&self, expected_id: &str) -> Result<String, DomainError> {
        self.with_committed_account(expected_id, None, |_, account| Ok(account.clone()))
    }

    pub(crate) fn with_committed_account<T>(
        &self,
        expected_id: &str,
        expected_epoch: Option<u64>,
        read: impl FnOnce(u64, &AccountScope) -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        self.with_committed_session(expected_id, expected_epoch, |epoch, snapshot| {
            read(epoch, &snapshot.account_scope)
        })
    }

    pub(crate) fn with_committed_session<T>(
        &self,
        expected_id: &str,
        expected_epoch: Option<u64>,
        read: impl FnOnce(u64, &mypikpak_domain::session::SessionSnapshot) -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        let state = self.state();
        let active = state.active.as_ref().ok_or(DomainError::SessionChanged)?;
        if !matches!(
            state.phase,
            SessionPhase::Authenticated | SessionPhase::Restoring
        ) || active.snapshot.session_id != expected_id
            || expected_epoch.is_some_and(|epoch| state.epoch != epoch)
        {
            return Err(DomainError::SessionChanged);
        }
        read(state.epoch, &active.snapshot)
    }

    /// QR-W2: runs a synchronous store write on the blocking pool keyed by
    /// the account captured under the session lock, then checks the fence
    /// again. The state lock is never held across the store call; a session
    /// change while the write ran returns `SessionChanged`.
    pub(crate) async fn with_committed_write<T, F>(
        &self,
        expected_id: &str,
        expected_epoch: Option<u64>,
        write: F,
    ) -> Result<T, DomainError>
    where
        T: Send + 'static,
        F: FnOnce(&AccountScope) -> Result<T, DomainError> + Send + 'static,
    {
        let (epoch, account) =
            self.with_committed_account(expected_id, expected_epoch, |epoch, account| {
                Ok((epoch, account.clone()))
            })?;
        let check = account.clone();
        let result = crate::shared::store_call::store_call(move || write(&account)).await;
        self.with_committed_account(expected_id, Some(epoch), |_, current| {
            if current == &check {
                Ok(())
            } else {
                Err(DomainError::SessionChanged)
            }
        })?;
        result
    }

    /// Waits for any in-flight startup restore to reach `Authenticated` for `expected_id`.
    /// Returns `Err(DomainError::SessionChanged)` if signed out or switched, or the
    /// restore error if definite auth failure occurred.
    pub async fn wait_authenticated(&self, expected_id: &str) -> Result<(), DomainError> {
        let mut rx = {
            let state = self.state();
            let active = state.active.as_ref().ok_or(DomainError::SessionChanged)?;
            if active.snapshot.session_id != expected_id {
                return Err(DomainError::SessionChanged);
            }
            match state.phase {
                SessionPhase::Authenticated => return Ok(()),
                SessionPhase::Restoring => state
                    .restore_gate
                    .as_ref()
                    .map(|tx| tx.subscribe())
                    .ok_or(DomainError::SessionChanged)?,
                _ => return Err(DomainError::SessionChanged),
            }
        };
        let result = rx
            .wait_for(Option::is_some)
            .await
            .map_err(|_| DomainError::SessionChanged)?;
        match result.as_ref() {
            Some(Ok(())) => Ok(()),
            Some(Err(error)) => Err(*error),
            None => Err(DomainError::SessionChanged),
        }
    }

    /// Waits for any in-flight startup restore to finish regardless of session id
    /// (used at transport/remote port boundaries where `expected_id` is not passed).
    pub async fn wait_restored(&self) -> Result<(), DomainError> {
        let mut rx = {
            let state = self.state();
            match state.phase {
                SessionPhase::Authenticated => return Ok(()),
                SessionPhase::Restoring => state
                    .restore_gate
                    .as_ref()
                    .map(|tx| tx.subscribe())
                    .ok_or(DomainError::SessionChanged)?,
                _ => return Err(DomainError::SessionChanged),
            }
        };
        let result = rx
            .wait_for(Option::is_some)
            .await
            .map_err(|_| DomainError::SessionChanged)?;
        match result.as_ref() {
            Some(Ok(())) => Ok(()),
            Some(Err(error)) => Err(*error),
            None => Err(DomainError::SessionChanged),
        }
    }

    pub(in crate::session) fn auth_remote(&self) -> Result<&dyn AuthRemote, DomainError> {
        self.capability.require_enabled(LOGIN_OPERATION)?;
        self.remote
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)
    }

    pub(in crate::session) async fn initialized(self: &Arc<Self>) -> InitResult {
        let mut pending = self
            .initialization
            .get_or_init(|| {
                let (done, pending) = watch::channel(None);
                let service = Arc::clone(self);
                // The initialization belongs to the service even when the first caller disappears.
                self.tasks.spawn(
                    "session.initialize",
                    crate::shared::tasks::TaskScope::Global,
                    async move {
                        let result = service
                            .initialize()
                            .await
                            .map_err(|error| (service.state().revision, error));
                        done.send_replace(Some(result));
                    },
                );
                pending
            })
            .clone();
        let result = pending
            .wait_for(Option::is_some)
            .await
            .map_err(|_| (self.state().revision, DomainError::SessionChanged))?;
        let Some(result) = result.as_ref() else {
            return Err((self.state().revision, DomainError::SessionChanged));
        };
        *result
    }

    pub(in crate::session) async fn initialize(self: &Arc<Self>) -> Result<(), DomainError> {
        let epoch = self.state().epoch;
        if let Some(scope) = self.store.read_revocation().await? {
            self.report_startup_stage("credential_read");
            return self.initialize_cleanup(epoch, scope, true).await;
        }
        let credential = self.store.load().await;
        self.report_startup_stage("credential_read");
        let Some(credential) = credential? else {
            return Ok(());
        };
        if self.auth_remote().is_err() {
            return Ok(());
        }
        let started = {
            let mut state = self.state();
            if !state.can_restore(epoch) {
                return Ok(());
            }
            state.start_restoring(&self.instance, credential.clone());
            true
        };
        if started {
            self.run_restore_refresh(epoch, credential);
        }
        Ok(())
    }

    // reuse-ignore: credential-restore backoff poller vs device-login QR poller; both drive shared::tasks::spawn_poller with different state machines and stop rules
    pub(in crate::session) fn run_restore_refresh(
        self: &Arc<Self>,
        epoch: u64,
        credential: StoredCredential,
    ) {
        let service = Arc::clone(self);
        let stop_service = Arc::clone(self);
        let spec = crate::shared::tasks::PollSpec::new(0)
            .with_stop(move || {
                let state = stop_service.state();
                state.epoch != epoch || state.phase != SessionPhase::Restoring
            })
            .with_next_delay(move |state| {
                let attempt = state.tick.saturating_sub(1);
                let delay_ms = crate::limits::SESSION_RESTORE_BASE_BACKOFF_MS
                    .saturating_mul(1_u64 << attempt.min(5))
                    .min(crate::limits::SESSION_RESTORE_MAX_BACKOFF_MS);
                Some(delay_ms)
            });
        self.tasks.spawn_poller(
            "session.restore-refresh",
            crate::shared::tasks::TaskScope::Global,
            spec,
            move |_poll| {
                let service = Arc::clone(&service);
                let credential = credential.clone();
                async move { service.restore_refresh_tick(epoch, credential).await }
            },
        );
    }

    async fn restore_refresh_tick(
        &self,
        epoch: u64,
        credential: StoredCredential,
    ) -> crate::shared::tasks::PollTick {
        {
            let state = self.state();
            if state.epoch != epoch || state.phase != SessionPhase::Restoring {
                return crate::shared::tasks::PollTick::Stop;
            }
        }
        let Ok(remote) = self.auth_remote() else {
            return crate::shared::tasks::PollTick::Stop;
        };
        match remote
            .refresh_tokens(&credential.account_scope, &credential.refresh_token)
            .await
        {
            Ok(verified) if verified.account_scope == credential.account_scope => {
                match self.commit_restore(epoch, verified).await {
                    Ok(()) => {
                        if self.state().active.is_some() {
                            self.report_startup_stage("session_restored");
                        }
                    }
                    Err(_) => {
                        let _ = self
                            .initialize_cleanup(epoch, credential.account_scope, false)
                            .await;
                    }
                }
                crate::shared::tasks::PollTick::Stop
            }
            Ok(_) | Err(DomainError::AuthDenied | DomainError::AuthExpired) => {
                let _ = self
                    .initialize_cleanup(epoch, credential.account_scope, false)
                    .await;
                crate::shared::tasks::PollTick::Stop
            }
            Err(_) => {
                let mut state = self.state();
                if state.epoch != epoch || state.phase != SessionPhase::Restoring {
                    return crate::shared::tasks::PollTick::Stop;
                }
                if !state.restore_retrying {
                    state.restore_retrying = true;
                    state.publish();
                }
                crate::shared::tasks::PollTick::Idle
            }
        }
    }

    pub(in crate::session) async fn commit_restore(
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
                if state.phase == SessionPhase::Restoring {
                    state.finish_restore(verified);
                } else {
                    state.authenticate(&self.instance, verified);
                }
                return Ok(());
            }
            state.cleanup.as_ref().map(|cleanup| cleanup.epoch)
        };
        if let Some(epoch) = compensation {
            let _ = self.cleanup_locked(epoch, CleanupMode::Logout(None)).await;
        }
        Ok(())
    }

    pub(in crate::session) async fn initialize_cleanup(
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
            state.revoke_memory_with_gate_error(Some(scope), DomainError::AuthExpired);
            if let Some(cleanup) = state.cleanup.as_mut() {
                cleanup.protected = marked;
            }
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
        let _ = sink.send(SessionEvent {
            snapshot: true,
            projection: state.projection(),
        });
        state.subscribers.insert(key, sink);
        SessionSubscription {
            key,
            state: Arc::clone(&self.state),
            receiver,
        }
    }

    pub async fn refresh_active_session(self: &Arc<Self>, session_id: &str) -> RefreshResult {
        let _ = self.initialized().await;
        let result = {
            let mut state = self.state();
            if !state.is_session(session_id, state.epoch) {
                return Err(DomainError::SessionChanged);
            }
            if state.phase == SessionPhase::Restoring {
                None
            } else if let Some(pending) = &state.refresh {
                Some(pending.subscribe())
            } else {
                let (done, pending) = watch::channel(None);
                state.refresh = Some(done.clone());
                let credential = state
                    .active
                    .as_ref()
                    .map(|active| active.credential.clone())
                    .ok_or(DomainError::SessionChanged)?;
                let epoch = state.epoch;
                let id = session_id.to_owned();
                let service = Arc::clone(self);
                self.tasks.spawn(
                    "session.refresh",
                    crate::shared::tasks::TaskScope::Global,
                    async move {
                        service.run_refresh(id, epoch, credential, done).await;
                    },
                );
                Some(pending)
            }
        };
        let Some(mut result) = result else {
            return self.wait_authenticated(session_id).await;
        };
        let outcome = result
            .wait_for(Option::is_some)
            .await
            .map_err(|_| DomainError::SessionChanged)?;
        match outcome.as_ref() {
            Some(outcome) => *outcome,
            None => Err(DomainError::SessionChanged),
        }
    }

    pub(in crate::session) async fn run_refresh(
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

    pub(in crate::session) async fn commit_refresh(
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
            let Some(active) = state.active.as_ref() else {
                return Err(DomainError::SessionChanged);
            };
            let scope = active.snapshot.account_scope.clone();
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
                let Some(active) = state.active.as_mut() else {
                    return Err(DomainError::SessionChanged);
                };
                active.credential = credential;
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

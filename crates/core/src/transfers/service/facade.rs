use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use mypikpak_domain::{error::DomainError, transfers::TransferId};
use tokio::{
    sync::{Mutex as AsyncMutex, mpsc, oneshot, watch},
    task::JoinHandle,
};

use crate::{
    capability::CapabilityService,
    session::SessionService,
    transfers::{
        UPLOAD_ENQUEUE_OPERATION,
        engine::{
            actor::spawn_command_loop,
            core::{Engine, EngineCommand},
        },
        ports::{Clock, DiagSink, TransferFileSystem, TransferRemote, TransferStore},
        power::PowerSignal,
        rate::RateLimiter,
        scheduler::Scheduler,
        state::{
            MAX_ACTIVE_DOWNLOADS, MAX_GLOBAL_DOWNLOAD_CONNECTIONS, MAX_GLOBAL_UPLOAD_CONNECTIONS,
            MAX_GLOBAL_UPLOAD_IN_FLIGHT_BYTES, valid_key,
        },
        store_call::NullStore,
        upload::{UploadAssembly, UploadPace},
        views::{
            ControlAction, ControlOutcome, ENQUEUE_OPERATION, RemoveOutcome, RevealResult,
            RevealStatus, TransferEvent, TransferSnapshot, UploadPaceView,
        },
    },
};

pub struct TransferService {
    pub(in crate::transfers) upload: Option<UploadAssembly>,
    pub(in crate::transfers) capability: Arc<CapabilityService>,
    pub(in crate::transfers) session: Arc<SessionService>,
    remote: Option<Arc<dyn TransferRemote>>,
    store: Option<Arc<dyn TransferStore>>,
    pub(in crate::transfers) files: Arc<dyn TransferFileSystem>,
    pub(in crate::transfers) clock: Arc<dyn Clock>,
    rate: Arc<RateLimiter>,
    commands: mpsc::UnboundedSender<EngineCommand>,
    pub(in crate::transfers) admission: AsyncMutex<()>,
    pub(in crate::transfers) folder_files_cache:
        Arc<AsyncMutex<Option<crate::transfers::upload::folder_jobs::files::FolderFilesCache>>>,
    engine: JoinHandle<()>,
    observer: JoinHandle<()>,
    workers: Arc<Mutex<HashMap<u64, JoinHandle<()>>>>,
    queued_count: Arc<AtomicUsize>,
    active_count: Arc<AtomicUsize>,
    busy: Arc<AtomicBool>,
    local_count: Arc<AtomicUsize>,
    power: PowerSignal,
}

impl Drop for TransferService {
    fn drop(&mut self) {
        self.power.set_active(false);
        self.engine.abort();
        self.observer.abort();
        for handle in crate::shared::sync::lock(&self.workers).values() {
            handle.abort();
        }
    }
}

impl TransferService {
    /// Subscribe before reading so an upload that settles during the WAL read
    /// cannot leave the caller sleeping. No polling or session observer replacement.
    pub async fn await_upload_outcome(
        &self,
        account: &mypikpak_domain::session::AccountScope,
        request_id: &str,
    ) -> Result<mypikpak_domain::library::UploadOutcome, DomainError> {
        use mypikpak_domain::library::UploadOutcome;
        let mut settlements = self
            .upload
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?
            .completion
            .settlements();
        let wait = async {
            loop {
                let result = self.upload_outcome(account, request_id)?;
                if result != UploadOutcome::Pending {
                    return Ok(result);
                }
                settlements
                    .changed()
                    .await
                    .map_err(|_| DomainError::Cancelled)?;
            }
        };
        tokio::time::timeout(
            std::time::Duration::from_millis(crate::limits::UPLOAD_OUTCOME_WAIT_MS),
            wait,
        )
        .await
        .map_err(|_| DomainError::OutcomeUnknown)?
    }
    pub fn upload_outcome(
        &self,
        account: &mypikpak_domain::session::AccountScope,
        request_id: &str,
    ) -> Result<mypikpak_domain::library::UploadOutcome, DomainError> {
        self.store
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?
            .upload_outcome(account, request_id)
            .map_err(|_| DomainError::StorageFailed)
    }

    /// SAI-R6: `None` when the queue has no upload task with this request id;
    /// `Some(UploadOutcome::Pending)` while it is still under way.
    pub fn find_upload(
        &self,
        account: &mypikpak_domain::session::AccountScope,
        request_id: &str,
    ) -> Result<Option<mypikpak_domain::library::UploadOutcome>, DomainError> {
        self.store
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?
            .find_upload(account, request_id)
            .map_err(|_| DomainError::StorageFailed)
    }

    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        remote: Option<Arc<dyn TransferRemote>>,
        store: Option<Arc<dyn TransferStore>>,
        files: Arc<dyn TransferFileSystem>,
        clock: Arc<dyn Clock>,
        rate_bytes_per_sec: u64,
    ) -> Arc<Self> {
        Self::with_uploads(
            capability,
            session,
            remote,
            store,
            files,
            clock,
            rate_bytes_per_sec,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_uploads(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        remote: Option<Arc<dyn TransferRemote>>,
        store: Option<Arc<dyn TransferStore>>,
        files: Arc<dyn TransferFileSystem>,
        clock: Arc<dyn Clock>,
        rate_bytes_per_sec: u64,
        upload: Option<UploadAssembly>,
        // TRF-D06: sink for the fixed-shape worker diagnostics (`worker_panic`).
        diag: Option<DiagSink>,
    ) -> Arc<Self> {
        Self::with_uploads_and_tasks(
            crate::shared::tasks::TaskRegistry::default(),
            capability,
            session,
            remote,
            store,
            files,
            clock,
            rate_bytes_per_sec,
            upload,
            diag,
        )
    }

    /// Same as [`Self::with_uploads`] but shares a host-wide task registry so
    /// the engine, observer and timers stop with exit teardown.
    #[allow(clippy::too_many_arguments)]
    // reuse-ignore: the facade constructor that builds `Engine` (field-name overlap only); with_uploads delegates here
    pub fn with_uploads_and_tasks(
        tasks: crate::shared::tasks::TaskRegistry,
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        remote: Option<Arc<dyn TransferRemote>>,
        store: Option<Arc<dyn TransferStore>>,
        files: Arc<dyn TransferFileSystem>,
        clock: Arc<dyn Clock>,
        rate_bytes_per_sec: u64,
        upload: Option<UploadAssembly>,
        diag: Option<DiagSink>,
    ) -> Arc<Self> {
        let rate = Arc::new(RateLimiter::new(Arc::clone(&clock), rate_bytes_per_sec));
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let (report_tx, report_rx) = mpsc::unbounded_channel();
        let workers: Arc<Mutex<HashMap<u64, JoinHandle<()>>>> = Arc::default();
        let queued_count = Arc::new(AtomicUsize::new(0));
        let active_count = Arc::new(AtomicUsize::new(0));
        let busy = Arc::new(AtomicBool::new(false));
        let local_count = Arc::new(AtomicUsize::new(0));
        let (power, _) = PowerSignal::new();
        let spawns = tasks;
        // LUP-B20: the engine and the provider hold the same gate.
        let pace = Arc::new(UploadPace::new(Arc::clone(&clock)));
        if let Some(upload) = &upload {
            upload.remote.bind_pace(Arc::clone(&pace));
        }
        let engine = Engine {
            upload: upload.clone(),
            capability: capability.clone(),
            session: Arc::clone(&session),
            remote: remote.clone(),
            store: store.clone().unwrap_or_else(|| Arc::new(NullStore)),
            files: Arc::clone(&files),
            clock: Arc::clone(&clock),
            rate: Arc::clone(&rate),
            current: None,
            tasks: HashMap::new(),
            revision: 0,
            scheduler: Scheduler::new(MAX_ACTIVE_DOWNLOADS),
            subscribers: Vec::new(),
            terminal_revision: 0,
            terminal_subscribers: Vec::new(),
            last_notified_terminal: HashMap::new(),
            attempts: std::sync::atomic::AtomicU64::new(0),
            workers: Arc::clone(&workers),
            reports: report_tx,
            connections: Arc::new(tokio::sync::Semaphore::new(MAX_GLOBAL_DOWNLOAD_CONNECTIONS)),
            upload_connections: Arc::new(tokio::sync::Semaphore::new(
                MAX_GLOBAL_UPLOAD_CONNECTIONS,
            )),
            upload_byte_budget: Arc::new(tokio::sync::Semaphore::new(
                MAX_GLOBAL_UPLOAD_IN_FLIGHT_BYTES,
            )),
            queued_count: Arc::clone(&queued_count),
            active_count: Arc::clone(&active_count),
            busy: Arc::clone(&busy),
            local_count: Arc::clone(&local_count),
            power: power.clone(),
            commands: command_tx.clone(),
            diag,
            spawns: spawns.clone(),
            folder_jobs: HashMap::new(),
            job_of_task: HashMap::new(),
            pace,
            pace_sent: UploadPaceView::default(),
            folders_dirty: std::collections::HashSet::new(),
            folders_removed: Vec::new(),
            folders_flush_pending: false,
            folders_speed_samples: std::collections::VecDeque::new(),
            folders_sent_bytes: 0,
            feeding_job: None,
            checking_job: None,
            scan_pending: HashMap::new(),
            folders_revision: 0,
            last_list_notify_ms: HashMap::new(),
            scan_last: HashMap::new(),
            drop_notified: std::collections::HashSet::new(),
            drop_wait_notified: std::collections::HashSet::new(),
            removed_drop_failures: std::collections::HashSet::new(),
            hold_restored: false,
        };
        let folder_files_cache = Arc::new(AsyncMutex::new(None));
        let observer_cache = Arc::clone(&folder_files_cache);
        let mut session_events = session.observe_commits();
        let observer_tx = command_tx.clone();
        let observer = spawns.spawn(
            "transfer.observer",
            crate::shared::tasks::TaskScope::Global,
            async move {
                while let Some(event) = session_events.recv().await {
                    if observer_tx.send(EngineCommand::SessionObserved).is_err() {
                        break;
                    }
                    if !event.snapshot {
                        *observer_cache.lock().await = None;
                    }
                }
            },
        );
        let engine_handle = spawn_command_loop(engine, command_rx, report_rx);
        Arc::new(Self {
            upload,
            capability,
            session,
            remote,
            store,
            files,
            clock,
            rate,
            commands: command_tx,
            admission: AsyncMutex::new(()),
            folder_files_cache,
            engine: engine_handle,
            observer,
            workers,
            queued_count,
            active_count,
            busy,
            local_count,
            power,
        })
    }

    pub(in crate::transfers) fn store(&self) -> Result<Arc<dyn TransferStore>, DomainError> {
        self.store.clone().ok_or(DomainError::StorageFailed)
    }

    pub(in crate::transfers) fn remote(&self) -> Result<Arc<dyn TransferRemote>, DomainError> {
        self.capability.require_enabled(ENQUEUE_OPERATION)?;
        self.remote
            .clone()
            .ok_or(DomainError::UnsupportedCapability)
    }

    /// Fire-and-forget command (LUP-B10 scan progress): a closed engine
    /// simply drops it.
    pub(in crate::transfers) fn send_command(&self, command: EngineCommand) {
        let _ = self.commands.send(command);
    }

    /// The store + non-empty-session preamble shared by the local read/control
    /// commands.
    pub(in crate::transfers) fn local_session(
        &self,
        expected: &str,
    ) -> Result<String, DomainError> {
        self.store()?;
        if expected.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        Ok(expected.to_string())
    }

    pub(in crate::transfers) async fn request<T>(
        &self,
        make: impl FnOnce(oneshot::Sender<Result<T, DomainError>>) -> EngineCommand,
    ) -> Result<T, DomainError> {
        let (tx, rx) = oneshot::channel();
        self.commands
            .send(make(tx))
            .map_err(|_| DomainError::StorageFailed)?;
        rx.await.map_err(|_| DomainError::StorageFailed)?
    }

    /// CLI-R16: while held, folder uploads of an earlier run load paused.
    /// Call before any queue access: the actor processes commands in send order,
    /// and loading occurs only while handling a queue command.
    pub fn hold_restored_folders(&self, hold: bool) {
        self.send_command(EngineCommand::HoldRestoredFolders { hold });
    }

    pub fn set_download_rate(&self, rate_bytes_per_sec: u64) {
        self.rate.set_rate(rate_bytes_per_sec);
    }

    /// Updates the running scheduler concurrency limit. Raising admits queued
    /// tasks immediately; lowering only stops new admissions.
    pub async fn set_max_concurrent(&self, max: usize) -> Result<(), DomainError> {
        if max == 0 {
            return Err(DomainError::InvalidInput);
        }
        self.request(|reply| EngineCommand::SetMaxConcurrent {
            kind: None,
            max,
            reply,
        })
        .await
    }

    pub async fn set_max_concurrent_for(
        &self,
        kind: crate::transfers::scheduler::TransferKind,
        max: usize,
    ) -> Result<(), DomainError> {
        if max == 0 {
            return Err(DomainError::InvalidInput);
        }
        self.request(|reply| EngineCommand::SetMaxConcurrent {
            kind: Some(kind),
            max,
            reply,
        })
        .await
    }

    pub fn set_prevent_sleep(&self, enabled: bool) {
        self.power.set_prevent_sleep(enabled);
    }

    pub fn queue_counts(&self) -> (usize, usize) {
        (
            self.queued_count.load(Ordering::Relaxed),
            self.active_count.load(Ordering::Relaxed),
        )
    }

    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Relaxed)
    }

    /// LC-70: unfinished single transfers plus unfinished folder jobs.
    pub fn local_transfer_count(&self) -> usize {
        self.local_count.load(Ordering::Relaxed)
    }

    pub fn observe_power(&self) -> watch::Receiver<bool> {
        self.power.subscribe()
    }

    pub async fn observe_terminal(
        &self,
    ) -> Result<
        (
            Vec<mypikpak_domain::settings::TerminalEvent>,
            mpsc::UnboundedReceiver<mypikpak_domain::settings::TerminalEvent>,
        ),
        DomainError,
    > {
        self.request(|reply| EngineCommand::ObserveTerminal { reply })
            .await
    }

    pub async fn snapshot(&self, expected: &str) -> Result<TransferSnapshot, DomainError> {
        self.store()?;
        if expected.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let expected = expected.to_string();
        self.request(|reply| EngineCommand::Snapshot { expected, reply })
            .await
    }

    pub async fn subscribe(
        &self,
        expected: &str,
    ) -> Result<mpsc::Receiver<TransferEvent>, DomainError> {
        self.store()?;
        if expected.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let expected = expected.to_string();
        self.request(|reply| EngineCommand::Subscribe { expected, reply })
            .await
    }

    pub async fn control(
        &self,
        expected: &str,
        action: ControlAction,
        ids: Vec<TransferId>,
    ) -> Result<ControlOutcome, DomainError> {
        self.store()?;
        if expected.trim().is_empty() || ids.is_empty() || ids.iter().any(|id| !valid_key(&id.0)) {
            return Err(DomainError::InvalidInput);
        }
        if matches!(action, ControlAction::Resume | ControlAction::Retry)
            && ids.iter().any(|id| !id.0.starts_with("u-"))
        {
            self.remote()?;
        }
        if matches!(action, ControlAction::Resume | ControlAction::Retry)
            && ids.iter().any(|id| id.0.starts_with("u-"))
        {
            self.require_upload(expected, UPLOAD_ENQUEUE_OPERATION)?;
        }
        let expected = expected.to_string();
        self.request(|reply| EngineCommand::Control {
            expected,
            action,
            ids,
            reply,
        })
        .await
    }

    pub async fn remove(
        &self,
        expected: &str,
        ids: Vec<TransferId>,
        delete_local_files: bool,
    ) -> Result<RemoveOutcome, DomainError> {
        self.store()?;
        if expected.trim().is_empty() || ids.is_empty() || ids.iter().any(|id| !valid_key(&id.0)) {
            return Err(DomainError::InvalidInput);
        }
        let expected = expected.to_string();
        self.request(|reply| EngineCommand::Remove {
            expected,
            ids,
            delete_local: delete_local_files,
            reply,
        })
        .await
    }

    pub async fn reveal(
        &self,
        expected: &str,
        id: &TransferId,
    ) -> Result<RevealResult, DomainError> {
        self.store()?;
        if expected.trim().is_empty() || !valid_key(&id.0) {
            return Err(DomainError::InvalidInput);
        }
        let expected = expected.to_string();
        let id = id.clone();
        let (final_file, name) = self
            .request(|reply| EngineCommand::RevealTarget {
                expected,
                id,
                reply,
            })
            .await?;
        let status = match self.files.reveal(&final_file).await? {
            crate::transfers::ports::RevealOutcome::Revealed => RevealStatus::Revealed,
            crate::transfers::ports::RevealOutcome::MissingOrReplaced => {
                RevealStatus::MissingOrReplaced
            }
        };
        Ok(RevealResult {
            status,
            target_name: name,
        })
    }
}

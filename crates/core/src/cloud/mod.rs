//! Cloud download tasks, shared polling and archive extraction orchestration.

pub mod ports;
pub mod precheck;
pub mod state;

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    cloud::{
        ArchiveExtractState, CloudAdmission, CloudTaskId, CloudTaskKind, CloudTaskRecord,
        CloudTaskState, SecretPassword, TarPackReceipt, TarPackRequest, TarTaskSnapshot,
        TarTaskState,
    },
    error::DomainError,
    session::AccountScope,
    transfers::OperationId,
};
use tokio::sync::{Mutex as AsyncMutex, Semaphore, mpsc};
use tokio::task::JoinSet;

use crate::{
    capability::CapabilityService,
    ledger::{
        IssueOutcome, OperationKind, Submission, SubmissionStatus, ports::SubmissionLedgerStore,
    },
    session::SessionService,
};

use ports::{
    ArchivePage, ArchiveRemote, CloudClock, CloudListRequest, CloudListScope, CloudPage,
    CloudRemote, CloudTaskResult, ExtractStatus,
};
pub use precheck::{LineCheck, LineStatus, LinkInput, TorrentInput, precheck_lines};
use state::{
    MAX_ARCHIVE_PATHS, MAX_CLOUD_LINES, MAX_LIST_PAGES, MAX_TAR_ENTRIES, POLL_INTERVAL_MS,
    SUBSCRIPTION_BUFFER, TAR_STATUS_CONCURRENCY, digest, display_label, random_tag,
    safe_entry_path, tar_file_name, valid_request_id, valid_token,
};

pub const CLOUD_CREATE_OPERATION: &str = "cloud.task.create";
pub const CLOUD_LIST_OPERATION: &str = "cloud.task.list";
pub const CLOUD_STATUS_OPERATION: &str = "cloud.task.status";
pub const CLOUD_REMOVE_OPERATION: &str = "cloud.task.remove";
pub const ARCHIVE_LIST_OPERATION: &str = "archive.list";
pub const ARCHIVE_EXTRACT_OPERATION: &str = "archive.extract";
pub const ARCHIVE_STATUS_OPERATION: &str = "archive.status";
pub const TAR_CREATE_OPERATION: &str = "cloud.tar.create";
pub const TAR_STATUS_OPERATION: &str = "cloud.tar.status";

#[derive(Clone, Debug)]
pub struct TarCreateInput {
    pub request_id: String,
    pub request: TarPackRequest,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TarCreateResult {
    pub operation_id: OperationId,
    pub state: TarTaskState,
    pub replayed: bool,
    pub error_code: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CloudCreateLine {
    pub index: u32,
    pub kind: CloudTaskKind,
    pub text: Option<String>,
    pub torrent_display_name: Option<String>,
    pub operation_id: OperationId,
}

#[derive(Clone, Debug)]
pub struct CloudCreateInput {
    pub request_id: String,
    pub target_folder_id: Option<String>,
    pub lines: Vec<CloudCreateLine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudTaskView {
    pub task_id: CloudTaskId,
    pub kind: CloudTaskKind,
    pub state: CloudTaskState,
    pub file_name: String,
    pub size_bytes: Option<u64>,
    pub progress_permille: u32,
    pub error_code: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingSubmission {
    pub operation_id: OperationId,
    pub line_index: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudSnapshot {
    pub session_id: String,
    pub revision: u64,
    pub polling: bool,
    pub unavailable: bool,
    pub active: Vec<CloudTaskView>,
    pub unresolved: Vec<CloudTaskView>,
    pub completed_count: u32,
    pub failed_count: u32,
    pub transferred_bytes: u64,
    pub total_bytes: u64,
    pub tar_tasks: Vec<TarTaskSnapshot>,
}

#[derive(Clone, Debug)]
pub enum CloudEvent {
    Snapshot(CloudSnapshot),
}

#[derive(Clone, Debug)]
pub struct CloudListing {
    pub tasks: Vec<CloudTaskView>,
    pub next_cursor: Option<String>,
    pub pending: Vec<PendingSubmission>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReconcileOutcome {
    Confirmed(CloudTaskId),
    Failed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudReconcile {
    pub operation_id: OperationId,
    pub outcome: ReconcileOutcome,
}

#[derive(Debug)]
pub struct ArchiveListInput {
    pub archive_file_id: String,
    pub inner_path: String,
    pub cursor: Option<String>,
    pub password: Option<SecretPassword>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveListing {
    pub archive_name: String,
    pub encrypted: bool,
    pub entries: Vec<mypikpak_domain::cloud::ArchiveEntry>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ArchiveIssueInput {
    pub archive_file_id: String,
    pub target_folder_id: String,
    pub selected_paths: Vec<String>,
}

#[derive(Debug)]
pub struct ExtractInput {
    pub operation_id: OperationId,
    pub archive_file_id: String,
    pub target_folder_id: String,
    pub selected_paths: Vec<String>,
    pub password: Option<SecretPassword>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractStart {
    pub operation_id: OperationId,
    pub extract_id: Option<String>,
    pub state: ArchiveExtractState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractStatusView {
    pub state: ArchiveExtractState,
    pub completed_count: u32,
    pub total_count: u32,
    pub extract_id: Option<String>,
}

struct Runtime {
    session_id: String,
    epoch: u64,
    generation: u64,
    revision: u64,
    polling: bool,
    unavailable: bool,
    active: Vec<CloudTaskView>,
    unresolved: Vec<CloudTaskView>,
    completed_count: u32,
    failed_count: u32,
    transferred_bytes: u64,
    total_bytes: u64,
    tar_tasks: Vec<TarTaskSnapshot>,
    subscribers: Vec<mpsc::Sender<CloudEvent>>,
    loop_running: bool,
    next_tick_ms: u64,
}

impl Runtime {
    fn new(session_id: String, epoch: u64, generation: u64) -> Self {
        Self {
            session_id,
            epoch,
            generation,
            revision: 0,
            polling: true,
            unavailable: false,
            active: Vec::new(),
            unresolved: Vec::new(),
            completed_count: 0,
            failed_count: 0,
            transferred_bytes: 0,
            total_bytes: 0,
            tar_tasks: Vec::new(),
            subscribers: Vec::new(),
            loop_running: false,
            next_tick_ms: 0,
        }
    }

    fn snapshot(&self) -> CloudSnapshot {
        CloudSnapshot {
            session_id: self.session_id.clone(),
            revision: self.revision,
            polling: self.polling,
            unavailable: self.unavailable,
            active: self.active.clone(),
            unresolved: self.unresolved.clone(),
            completed_count: self.completed_count,
            failed_count: self.failed_count,
            transferred_bytes: self.transferred_bytes,
            total_bytes: self.total_bytes,
            tar_tasks: self.tar_tasks.clone(),
        }
    }

    fn has_non_terminal(&self) -> bool {
        !self.active.is_empty()
            || !self.unresolved.is_empty()
            || self.unavailable
            || self
                .tar_tasks
                .iter()
                .any(|task| !matches!(task.state, TarTaskState::Confirmed | TarTaskState::Failed))
    }
}

#[derive(Default)]
struct Inner {
    runtime: Option<Runtime>,
    next_generation: u64,
}

struct Collected {
    active: Vec<CloudTaskView>,
    unresolved: Vec<CloudTaskView>,
    resolved_completed: u32,
    resolved_failed: u32,
    tar_tasks: Vec<TarTaskSnapshot>,
}

pub struct CloudService {
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    cloud: Option<Arc<dyn CloudRemote>>,
    archive: Option<Arc<dyn ArchiveRemote>>,
    ledger: Option<Arc<dyn SubmissionLedgerStore>>,
    clock: Arc<dyn CloudClock>,
    inner: Mutex<Inner>,
    refresh_lock: AsyncMutex<()>,
    tar_commit_lock: AsyncMutex<()>,
    extract_lock: AsyncMutex<()>,
}

impl CloudService {
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        cloud: Option<Arc<dyn CloudRemote>>,
        archive: Option<Arc<dyn ArchiveRemote>>,
        ledger: Option<Arc<dyn SubmissionLedgerStore>>,
        clock: Arc<dyn CloudClock>,
    ) -> Arc<Self> {
        Arc::new(Self {
            capability,
            session,
            cloud,
            archive,
            ledger,
            clock,
            inner: Mutex::new(Inner::default()),
            refresh_lock: AsyncMutex::new(()),
            tar_commit_lock: AsyncMutex::new(()),
            extract_lock: AsyncMutex::new(()),
        })
    }

    fn account(&self, expected: &str, epoch: u64) -> Result<AccountScope, DomainError> {
        self.session
            .with_committed_account(expected, Some(epoch), |_, scope| Ok(scope.clone()))
    }

    fn fence(&self, expected: &str, epoch: u64) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))
    }

    fn require_cloud(&self, expected: &str, operation: &str) -> Result<u64, DomainError> {
        let epoch = self
            .session
            .with_committed_account(expected, None, |epoch, _| Ok(epoch))?;
        if self.cloud.is_none() {
            return Err(DomainError::UnsupportedCapability);
        }
        self.capability.require_enabled(operation)?;
        Ok(epoch)
    }

    fn require_archive(&self, expected: &str, operation: &str) -> Result<u64, DomainError> {
        let epoch = self
            .session
            .with_committed_account(expected, None, |epoch, _| Ok(epoch))?;
        if self.archive.is_none() {
            return Err(DomainError::UnsupportedCapability);
        }
        self.capability.require_enabled(operation)?;
        Ok(epoch)
    }

    fn cloud_remote(&self) -> Result<Arc<dyn CloudRemote>, DomainError> {
        self.cloud.clone().ok_or(DomainError::UnsupportedCapability)
    }

    fn archive_remote(&self) -> Result<Arc<dyn ArchiveRemote>, DomainError> {
        self.archive
            .clone()
            .ok_or(DomainError::UnsupportedCapability)
    }

    fn ledger(&self) -> Result<Arc<dyn SubmissionLedgerStore>, DomainError> {
        self.ledger
            .clone()
            .ok_or(DomainError::UnsupportedCapability)
    }

    async fn ledger_call<T: Send + 'static>(
        ledger: &Arc<dyn SubmissionLedgerStore>,
        job: impl FnOnce(&dyn SubmissionLedgerStore) -> Result<T, DomainError> + Send + 'static,
    ) -> Result<T, DomainError> {
        let ledger = ledger.clone();
        tokio::task::spawn_blocking(move || job(ledger.as_ref()))
            .await
            .map_err(|_| DomainError::StorageFailed)?
    }

    pub async fn create_tasks(
        self: &Arc<Self>,
        expected: &str,
        input: CloudCreateInput,
    ) -> Result<Vec<CloudAdmission>, DomainError> {
        validate_create(&input)?;
        let epoch = self.require_cloud(expected, CLOUD_CREATE_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        let now = self.clock.now_ms();
        let mut admissions = Vec::with_capacity(input.lines.len());
        for line in input.lines {
            let request_digest = line_digest(&line, input.target_folder_id.as_deref());
            let submission = Submission {
                account: account.clone(),
                operation_id: line.operation_id.clone(),
                kind: OperationKind::Cloud,
                request_id: input.request_id.clone(),
                key: line.index.to_string(),
                digest: request_digest,
                status: SubmissionStatus::Pending,
                attempts: 0,
                remote_ids: Vec::new(),
                extract_id: None,
                created_at: now,
                updated_at: now,
            };
            let issued = Self::ledger_call(&ledger, {
                let submission = submission.clone();
                move |store| store.issue_operation(&submission)
            })
            .await?;
            let mut row = match issued {
                IssueOutcome::Conflict => return Err(DomainError::RequestConflict),
                IssueOutcome::Replayed(existing) => {
                    admissions.push(replayed_admission(existing));
                    continue;
                }
                IssueOutcome::Inserted => submission,
            };
            self.fence(expected, epoch)?;
            let request = ports::CloudCreateRequest {
                operation: line.operation_id.clone(),
                kind: line.kind,
                text: line.text,
                torrent_display: line.torrent_display_name,
                target_folder_id: input.target_folder_id.clone(),
            };
            let outcome = remote.create_task(&account, request).await;
            // A reply arriving after a session switch commits nothing.
            self.fence(expected, epoch)?;
            match outcome {
                Ok(receipt) => {
                    row.status = SubmissionStatus::Confirmed;
                    row.remote_ids = vec![receipt.task_id.0.clone()];
                    row.updated_at = self.clock.now_ms();
                    self.commit_row(&ledger, row, SubmissionStatus::Pending, 0)
                        .await?;
                    admissions.push(CloudAdmission {
                        operation_id: line.operation_id,
                        task_id: Some(receipt.task_id),
                        error: None,
                    });
                }
                Err(DomainError::OutcomeUnknown) => {
                    row.status = SubmissionStatus::OutcomeUnknown;
                    row.updated_at = self.clock.now_ms();
                    self.commit_row(&ledger, row, SubmissionStatus::Pending, 0)
                        .await?;
                    admissions.push(CloudAdmission {
                        operation_id: line.operation_id,
                        task_id: None,
                        error: Some(DomainError::OutcomeUnknown),
                    });
                }
                Err(error) => {
                    row.status = SubmissionStatus::Failed;
                    row.updated_at = self.clock.now_ms();
                    self.commit_row(&ledger, row, SubmissionStatus::Pending, 0)
                        .await?;
                    admissions.push(CloudAdmission {
                        operation_id: line.operation_id,
                        task_id: None,
                        error: Some(error),
                    });
                }
            }
        }
        let has_submitted = admissions.iter().any(|admission| {
            admission.task_id.is_some()
                || matches!(admission.error, Some(DomainError::OutcomeUnknown))
        });
        if has_submitted && self.has_subscribers(expected) {
            let _ = self.refresh(expected).await;
            self.maybe_start_loop(expected);
        }
        Ok(admissions)
    }

    /// Tar is deliberately kept in the cloud ledger namespace but out of cloud-task counters.
    /// This private gate owns the PR-28 commit boundary: it covers the ledger call and the
    /// subsequent session fence rather than reusing the session read lock.
    pub async fn create_tar_pack(
        self: &Arc<Self>,
        expected: &str,
        input: TarCreateInput,
    ) -> Result<TarCreateResult, DomainError> {
        let mut ids = input.request.entry_ids;
        ids.sort();
        ids.dedup();
        if !valid_request_id(&input.request_id)
            || ids.is_empty()
            || ids.len() > MAX_TAR_ENTRIES
            || ids.iter().any(|id| !valid_token(id))
            || input
                .request
                .origin_folder_id
                .as_ref()
                .is_some_and(|id| !valid_token(id))
        {
            return Err(DomainError::InvalidInput);
        }
        let file_name =
            tar_file_name(&input.request.file_name).ok_or(DomainError::TarNameInvalid)?;
        let epoch = self.require_cloud(expected, TAR_CREATE_OPERATION)?;
        self.capability.require_enabled(TAR_STATUS_OPERATION)?;
        self.capability.require_enabled(CLOUD_LIST_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        let operation_id = OperationId(random_tag(&[expected, &input.request_id, &file_name]));
        let now = self.clock.now_ms();
        let row = Submission {
            account: account.clone(),
            operation_id: operation_id.clone(),
            kind: OperationKind::Cloud,
            request_id: input.request_id,
            key: "tar:pack".into(),
            digest: digest(&[
                "tar:1",
                input.request.origin_folder_id.as_deref().unwrap_or(""),
                &ids.join("\u{1f}"),
                &file_name,
            ]),
            status: SubmissionStatus::Pending,
            attempts: 0,
            remote_ids: vec![],
            extract_id: None,
            created_at: now,
            updated_at: now,
        };
        let _gate = self.tar_commit_lock.lock().await;
        // The gate serializes the durable issue/commit boundary.  Re-checking after
        // acquiring it prevents a writer queued behind an account change from
        // creating an old-account ledger row.
        self.fence(expected, epoch)?;
        let issued = Self::ledger_call(&ledger, {
            let row = row.clone();
            move |store| store.issue_operation(&row)
        })
        .await?;
        let row = match issued {
            IssueOutcome::Conflict => return Err(DomainError::RequestConflict),
            IssueOutcome::Replayed(existing) => {
                return Ok(TarCreateResult {
                    operation_id: existing.operation_id,
                    state: tar_state(existing.status),
                    replayed: true,
                    error_code: None,
                });
            }
            IssueOutcome::Inserted => row,
        };
        self.fence(expected, epoch)?;
        {
            let mut inner = self.inner.lock().unwrap();
            let runtime = runtime_locked(&mut inner, expected, epoch);
            runtime.tar_tasks.push(TarTaskSnapshot {
                operation_id: operation_id.clone(),
                state: TarTaskState::Pending,
                file_name: Some(file_name.clone()),
                origin_label: None,
                error_code: None,
            });
            emit_snapshot(runtime);
        }
        let request = TarPackRequest {
            entry_ids: ids,
            origin_folder_id: input.request.origin_folder_id,
            file_name,
        };
        let result = match remote
            .create_tar_pack(&account, &request, &operation_id)
            .await
        {
            Ok(TarPackReceipt { .. }) => Ok(TarCreateResult {
                operation_id,
                state: TarTaskState::Pending,
                replayed: false,
                error_code: None,
            }),
            Err(DomainError::OutcomeUnknown) => {
                self.fence(expected, epoch)?;
                let mut next = row;
                next.status = SubmissionStatus::OutcomeUnknown;
                next.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, next, SubmissionStatus::Pending, 0)
                    .await?;
                Ok(TarCreateResult {
                    operation_id,
                    state: TarTaskState::OutcomeUnknown,
                    replayed: false,
                    error_code: None,
                })
            }
            Err(_) => {
                self.fence(expected, epoch)?;
                let mut next = row;
                next.status = SubmissionStatus::Failed;
                next.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, next, SubmissionStatus::Pending, 0)
                    .await?;
                let mut inner = self.inner.lock().unwrap();
                if let Some(runtime) = inner
                    .runtime
                    .as_mut()
                    .filter(|runtime| runtime.session_id == expected && runtime.epoch == epoch)
                {
                    if let Some(task) = runtime
                        .tar_tasks
                        .iter_mut()
                        .find(|task| task.operation_id == operation_id)
                    {
                        task.state = TarTaskState::Failed;
                        task.error_code = Some("tar_pack_failed".into());
                    }
                    emit_snapshot(runtime);
                }
                return Ok(TarCreateResult {
                    operation_id,
                    state: TarTaskState::Failed,
                    replayed: false,
                    error_code: Some("tar_pack_failed".into()),
                });
            }
        };
        if result.is_ok() && self.has_subscribers(expected) {
            let _ = self.refresh(expected).await;
            self.maybe_start_loop(expected);
        }
        result
    }

    pub async fn get_tar_status(
        &self,
        expected: &str,
        operation_id: &OperationId,
    ) -> Result<TarTaskSnapshot, DomainError> {
        let epoch = self.require_cloud(expected, TAR_STATUS_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        let mut row = Self::ledger_call(&ledger, {
            let account = account.clone();
            let operation_id = operation_id.clone();
            move |store| store.get_operation(&account, &operation_id)
        })
        .await?
        .ok_or(DomainError::TarOperationNotFound)?;
        if row.kind != OperationKind::Cloud || row.key != "tar:pack" {
            return Err(DomainError::TarOperationNamespaceMismatch);
        }
        // An explicit read must never overtake a create while its receipt is
        // being classified and durably recorded. The ledger row's own recorded
        // state is the authoritative answer and, importantly, performs no
        // provider read.
        let Ok(_gate) = self.tar_commit_lock.try_lock() else {
            return Ok(TarTaskSnapshot {
                operation_id: operation_id.clone(),
                state: tar_state(row.status),
                file_name: None,
                origin_label: None,
                error_code: None,
            });
        };
        let raw = remote.get_tar_status(&account, operation_id).await?;
        if raw.operation_id != *operation_id {
            return Err(DomainError::TarOperationNamespaceMismatch);
        }
        let previous = row.status;
        if matches!(raw.state, TarTaskState::Confirmed | TarTaskState::Failed)
            && matches!(
                previous,
                SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown
            )
        {
            row.status = if raw.state == TarTaskState::Confirmed {
                SubmissionStatus::Confirmed
            } else {
                SubmissionStatus::Failed
            };
            row.updated_at = self.clock.now_ms();
            self.commit_row(&ledger, row, previous, 0).await?;
        }
        Ok(TarTaskSnapshot {
            operation_id: operation_id.clone(),
            state: raw.state,
            file_name: raw.file_name.as_deref().and_then(display_label),
            origin_label: raw.origin_label.as_deref().and_then(display_label),
            error_code: raw
                .error_code
                .as_deref()
                .filter(|code| matches!(*code, "tar_rejected" | "tar_pack_failed"))
                .map(str::to_owned)
                .or_else(|| raw.error_code.as_ref().map(|_| "tar_pack_failed".into())),
        })
    }

    async fn commit_row(
        &self,
        ledger: &Arc<dyn SubmissionLedgerStore>,
        row: Submission,
        previous: SubmissionStatus,
        attempt: u64,
    ) -> Result<(), DomainError> {
        let updated = Self::ledger_call(ledger, move |store| {
            store.update_operation(&row, previous, attempt)
        })
        .await?;
        if updated {
            Ok(())
        } else {
            Err(DomainError::OutcomeUnknown)
        }
    }

    pub async fn reconcile_submission(
        &self,
        expected: &str,
        operation_id: &OperationId,
    ) -> Result<CloudReconcile, DomainError> {
        if !valid_token(&operation_id.0) {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_cloud(expected, CLOUD_STATUS_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        let mut row = Self::ledger_call(&ledger, {
            let (account, operation) = (account.clone(), operation_id.clone());
            move |store| store.get_operation(&account, &operation)
        })
        .await?
        .ok_or(DomainError::TaskNotFound)?;
        if row.kind != OperationKind::Cloud {
            return Err(DomainError::TaskNotFound);
        }
        let known = |outcome: ReconcileOutcome, operation_id: &OperationId| CloudReconcile {
            operation_id: operation_id.clone(),
            outcome,
        };
        match row.status {
            SubmissionStatus::Confirmed => {
                let task = row
                    .remote_ids
                    .first()
                    .cloned()
                    .ok_or(DomainError::TaskNotFound)?;
                return Ok(known(
                    ReconcileOutcome::Confirmed(CloudTaskId(task)),
                    operation_id,
                ));
            }
            SubmissionStatus::Failed => {
                return Ok(known(ReconcileOutcome::Failed, operation_id));
            }
            SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown => {}
        }
        self.fence(expected, epoch)?;
        let result = remote.get_task_result(&account, operation_id).await;
        self.fence(expected, epoch)?;
        let previous = row.status;
        match result? {
            CloudTaskResult::Confirmed(receipt) => {
                row.status = SubmissionStatus::Confirmed;
                row.remote_ids = vec![receipt.task_id.0.clone()];
                row.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, row, previous, 0).await?;
                Ok(known(
                    ReconcileOutcome::Confirmed(receipt.task_id),
                    operation_id,
                ))
            }
            CloudTaskResult::Failed { .. } | CloudTaskResult::Absent => {
                row.status = SubmissionStatus::Failed;
                row.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, row, previous, 0).await?;
                Ok(known(ReconcileOutcome::Failed, operation_id))
            }
            CloudTaskResult::Unknown => {
                if previous == SubmissionStatus::Pending {
                    row.status = SubmissionStatus::OutcomeUnknown;
                    row.updated_at = self.clock.now_ms();
                    self.commit_row(&ledger, row, previous, 0).await?;
                }
                Ok(known(ReconcileOutcome::Unknown, operation_id))
            }
        }
    }

    pub async fn list_tasks(
        self: &Arc<Self>,
        expected: &str,
        cursor: Option<&str>,
    ) -> Result<CloudListing, DomainError> {
        if cursor.is_some_and(|value| !valid_token(value) || value.len() > 512) {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_cloud(expected, CLOUD_LIST_OPERATION)?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        self.fence(expected, epoch)?;
        let page: CloudPage = remote
            .list_tasks(
                &account,
                CloudListRequest {
                    scope: CloudListScope::All,
                    cursor: cursor.map(str::to_string),
                },
            )
            .await?;
        self.fence(expected, epoch)?;
        let pending = self.pending_submissions(&account).await?;
        if cursor.is_none() && self.has_subscribers(expected) {
            let _ = self.refresh(expected).await;
            self.maybe_start_loop(expected);
        }
        Ok(CloudListing {
            tasks: page.tasks.into_iter().map(view_of).collect(),
            next_cursor: page.next_cursor,
            pending,
        })
    }

    async fn pending_submissions(
        &self,
        account: &str,
    ) -> Result<Vec<PendingSubmission>, DomainError> {
        let Some(ledger) = self.ledger.clone() else {
            return Ok(Vec::new());
        };
        let account = account.to_string();
        let rows = Self::ledger_call(&ledger, move |store| {
            store.list_unresolved(&account, OperationKind::Cloud)
        })
        .await?;
        Ok(rows
            .into_iter()
            .filter(|row| !row.key.starts_with("tar:"))
            .map(|row| PendingSubmission {
                line_index: row.key.parse().unwrap_or(0),
                operation_id: row.operation_id,
            })
            .collect())
    }

    pub async fn remove_task(
        &self,
        expected: &str,
        task_id: &CloudTaskId,
    ) -> Result<(), DomainError> {
        if !valid_token(&task_id.0) {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_cloud(expected, CLOUD_REMOVE_OPERATION)?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        self.fence(expected, epoch)?;
        // Removes the remote task record only; cloud files are never deleted.
        remote.remove_task_record(&account, task_id).await?;
        self.fence(expected, epoch)?;
        let mut inner = self.inner.lock().unwrap();
        if let Some(runtime) = inner
            .runtime
            .as_mut()
            .filter(|runtime| runtime.session_id == expected)
        {
            runtime.active.retain(|task| &task.task_id != task_id);
            runtime.unresolved.retain(|task| &task.task_id != task_id);
            emit_snapshot(runtime);
        }
        Ok(())
    }

    pub async fn subscribe(
        self: &Arc<Self>,
        expected: &str,
    ) -> Result<mpsc::Receiver<CloudEvent>, DomainError> {
        let epoch = self.require_cloud(expected, CLOUD_LIST_OPERATION)?;
        let account = self.account(expected, epoch)?;
        let recovered = if self
            .capability
            .require_enabled(TAR_STATUS_OPERATION)
            .is_ok()
        {
            if let Some(ledger) = self.ledger.clone() {
                Self::ledger_call(&ledger, move |store| {
                    store.list_unresolved(&account, OperationKind::Cloud)
                })
                .await?
                .into_iter()
                .filter(|row| row.key == "tar:pack")
                .map(|row| TarTaskSnapshot {
                    operation_id: row.operation_id,
                    state: tar_state(row.status),
                    file_name: None,
                    origin_label: None,
                    error_code: None,
                })
                .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        let (sender, receiver) = mpsc::channel(SUBSCRIPTION_BUFFER);
        {
            let mut inner = self.inner.lock().unwrap();
            let runtime = runtime_locked(&mut inner, expected, epoch);
            let has_recovered = !recovered.is_empty();
            if has_recovered {
                runtime.tar_tasks = recovered;
                runtime.revision += 1;
            }
            // Every new subscriber owns the current runtime snapshot before
            // registration and before any provider read, so subscribe callers
            // always receive a first frame even if refresh fails or changes session.
            let snapshot = runtime.snapshot();
            if sender.try_send(CloudEvent::Snapshot(snapshot)).is_err() {
                return Err(DomainError::OutcomeUnknown);
            }
            runtime.subscribers.push(sender);
        }
        if !self
            .inner
            .lock()
            .unwrap()
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.session_id == expected && !runtime.tar_tasks.is_empty())
        {
            let _ = self.refresh(expected).await;
        }
        self.maybe_start_loop(expected);
        Ok(receiver)
    }

    fn has_subscribers(&self, expected: &str) -> bool {
        self.inner
            .lock()
            .unwrap()
            .runtime
            .as_ref()
            .is_some_and(|runtime| {
                runtime.session_id == expected && !runtime.subscribers.is_empty()
            })
    }

    fn maybe_start_loop(self: &Arc<Self>, expected: &str) {
        let should_start = {
            let mut inner = self.inner.lock().unwrap();
            let Some(runtime) = inner.runtime.as_mut().filter(|runtime| {
                runtime.session_id == expected
                    && runtime.polling
                    && !runtime.subscribers.is_empty()
                    && runtime.has_non_terminal()
                    && !runtime.loop_running
            }) else {
                return;
            };
            runtime.loop_running = true;
            runtime.next_tick_ms = self.clock.now_ms().saturating_add(POLL_INTERVAL_MS);
            true
        };
        if should_start {
            self.spawn_loop(expected.to_owned());
        }
    }

    pub fn start_recovery(self: &Arc<Self>, expected: &str) {
        self.maybe_start_loop(expected);
    }

    pub async fn set_polling(
        self: &Arc<Self>,
        expected: &str,
        enabled: bool,
    ) -> Result<bool, DomainError> {
        let epoch = self.require_cloud(expected, CLOUD_LIST_OPERATION)?;
        {
            let mut inner = self.inner.lock().unwrap();
            let runtime = runtime_locked(&mut inner, expected, epoch);
            runtime.polling = enabled;
            if enabled {
                runtime.next_tick_ms = self.clock.now_ms().saturating_add(POLL_INTERVAL_MS);
            }
            runtime.revision += 1;
            let snapshot = runtime.snapshot();
            send_snapshot(runtime, snapshot);
        }
        if enabled {
            self.maybe_start_loop(expected);
        }
        Ok(enabled)
    }

    /// One shared polling tick; also used by deterministic tests.
    pub async fn refresh(&self, expected: &str) -> Result<(), DomainError> {
        let epoch = self
            .session
            .with_committed_account(expected, None, |epoch, _| Ok(epoch))?;
        let _single = self.refresh_lock.lock().await;
        let epoch = self
            .session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(epoch))?;
        let generation = {
            let mut inner = self.inner.lock().unwrap();
            runtime_locked(&mut inner, expected, epoch).generation
        };
        let result = self.collect(expected, epoch).await;
        self.publish(expected, epoch, generation, result)
    }

    async fn collect(&self, expected: &str, epoch: u64) -> Result<Collected, DomainError> {
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        let mut active_records = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen = HashSet::new();
        let mut finished = false;
        for _ in 0..MAX_LIST_PAGES {
            self.fence(expected, epoch)?;
            let page = remote
                .list_tasks(
                    &account,
                    CloudListRequest {
                        scope: CloudListScope::Active,
                        cursor: cursor.clone(),
                    },
                )
                .await?;
            self.fence(expected, epoch)?;
            active_records.extend(page.tasks);
            match page.next_cursor {
                None => {
                    finished = true;
                    break;
                }
                Some(token) => {
                    if !seen.insert(token.clone()) {
                        return Err(DomainError::PaginationLimit);
                    }
                    cursor = Some(token);
                }
            }
        }
        if !finished {
            return Err(DomainError::PaginationLimit);
        }
        let (previous_active, previous_unresolved, previous_tar) = {
            let inner = self.inner.lock().unwrap();
            match inner
                .runtime
                .as_ref()
                .filter(|runtime| runtime.session_id == expected)
            {
                Some(runtime) => (
                    runtime.active.clone(),
                    runtime.unresolved.clone(),
                    runtime.tar_tasks.clone(),
                ),
                None => (Vec::new(), Vec::new(), Vec::new()),
            }
        };
        let fresh: HashMap<CloudTaskId, CloudTaskRecord> = active_records
            .into_iter()
            .map(|record| (record.task_id.clone(), record))
            .collect();
        let mut resolved_completed = 0;
        let mut resolved_failed = 0;
        let mut unresolved = Vec::new();
        let mut lookup = Vec::new();
        let mut candidates: Vec<CloudTaskView> = previous_active
            .into_iter()
            .filter(|task| !fresh.contains_key(&task.task_id))
            .collect();
        candidates.extend(
            previous_unresolved
                .into_iter()
                .filter(|task| !fresh.contains_key(&task.task_id)),
        );
        let mut seen_candidates = HashSet::new();
        for task in candidates {
            if !seen_candidates.insert(task.task_id.clone()) {
                continue;
            }
            self.fence(expected, epoch)?;
            let probed = remote.get_task(&account, &task.task_id).await;
            self.fence(expected, epoch)?;
            match probed {
                Ok(record) if record.state.is_active() => {
                    unresolved.push(task);
                    let _ = record;
                }
                Ok(record) => {
                    count_resolved(&record.state, &mut resolved_completed, &mut resolved_failed);
                }
                Err(DomainError::TaskNotFound) => lookup.push(task),
                Err(error) => {
                    let mut task = task;
                    task.error_code = Some(stable_code(error).into());
                    unresolved.push(task);
                }
            }
        }
        if !lookup.is_empty() {
            let found = self
                .completed_lookup(expected, epoch, &account, &lookup)
                .await;
            for task in lookup {
                match found.get(&task.task_id) {
                    Some(state) => {
                        count_resolved(state, &mut resolved_completed, &mut resolved_failed);
                    }
                    None => {
                        let mut task = task;
                        task.state = CloudTaskState::OutcomeUnknown;
                        task.error_code = Some("task_not_found".into());
                        unresolved.push(task);
                    }
                }
            }
        }
        let mut active: Vec<CloudTaskView> = fresh
            .values()
            .filter(|record| record.state.is_active())
            .cloned()
            .map(view_of)
            .collect();
        active.sort_by(|a, b| a.task_id.0.cmp(&b.task_id.0));
        unresolved.retain(|task| !fresh.contains_key(&task.task_id));
        unresolved.sort_by(|a, b| a.task_id.0.cmp(&b.task_id.0));
        let tar_allowed = self
            .capability
            .require_enabled(TAR_STATUS_OPERATION)
            .is_ok();
        let mut tar_slots = vec![None; previous_tar.len()];
        let mut join_set = JoinSet::new();
        let semaphore = Arc::new(Semaphore::new(TAR_STATUS_CONCURRENCY));
        for (index, task) in previous_tar.into_iter().enumerate() {
            if matches!(task.state, TarTaskState::Confirmed | TarTaskState::Failed) || !tar_allowed
            {
                tar_slots[index] = Some(task);
                continue;
            }
            let semaphore = Arc::clone(&semaphore);
            let remote = Arc::clone(&remote);
            let account = account.clone();
            join_set.spawn(async move {
                let _permit = semaphore.acquire_owned().await.ok();
                let res = remote.get_tar_status(&account, &task.operation_id).await;
                (index, task, res)
            });
        }
        while let Some(joined) = join_set.join_next().await {
            let Ok((index, task, res)) = joined else {
                continue;
            };
            let next = match res {
                Ok(raw) if raw.operation_id == task.operation_id => {
                    if matches!(raw.state, TarTaskState::Confirmed | TarTaskState::Failed) {
                        self.persist_tar_terminal(&account, &task.operation_id, raw.state)
                            .await?;
                    }
                    TarTaskSnapshot {
                        operation_id: task.operation_id,
                        state: raw.state,
                        file_name: raw
                            .file_name
                            .as_deref()
                            .and_then(display_label)
                            .or(task.file_name),
                        origin_label: raw.origin_label.as_deref().and_then(display_label),
                        error_code: raw
                            .error_code
                            .as_deref()
                            .filter(|code| matches!(*code, "tar_rejected" | "tar_pack_failed"))
                            .map(str::to_owned)
                            .or_else(|| raw.error_code.map(|_| "tar_pack_failed".into())),
                    }
                }
                Ok(_) => TarTaskSnapshot {
                    state: TarTaskState::OutcomeUnknown,
                    error_code: Some("tar_pack_failed".into()),
                    ..task
                },
                Err(_) => task,
            };
            tar_slots[index] = Some(next);
        }
        let tar_tasks: Vec<TarTaskSnapshot> = tar_slots.into_iter().flatten().collect();
        Ok(Collected {
            active,
            unresolved,
            resolved_completed,
            resolved_failed,
            tar_tasks,
        })
    }

    async fn persist_tar_terminal(
        &self,
        account: &AccountScope,
        operation_id: &OperationId,
        state: TarTaskState,
    ) -> Result<(), DomainError> {
        let ledger = self.ledger()?;
        let account = account.clone();
        let operation_id = operation_id.clone();
        let Some(mut row) = Self::ledger_call(&ledger, move |store| {
            store.get_operation(&account, &operation_id)
        })
        .await?
        else {
            return Err(DomainError::TarOperationNotFound);
        };
        if row.kind != OperationKind::Cloud || row.key != "tar:pack" {
            return Err(DomainError::TarOperationNamespaceMismatch);
        }
        let previous = row.status;
        if matches!(
            previous,
            SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown
        ) {
            row.status = if state == TarTaskState::Confirmed {
                SubmissionStatus::Confirmed
            } else {
                SubmissionStatus::Failed
            };
            row.updated_at = self.clock.now_ms();
            self.commit_row(&ledger, row, previous, 0).await?;
        }
        Ok(())
    }

    async fn completed_lookup(
        &self,
        expected: &str,
        epoch: u64,
        account: &AccountScope,
        wanted: &[CloudTaskView],
    ) -> HashMap<CloudTaskId, CloudTaskState> {
        let Ok(remote) = self.cloud_remote() else {
            return HashMap::new();
        };
        let mut found = HashMap::new();
        let mut cursor: Option<String> = None;
        let mut seen = HashSet::new();
        for _ in 0..MAX_LIST_PAGES {
            if self.fence(expected, epoch).is_err() {
                break;
            }
            let page = match remote
                .list_tasks(
                    account,
                    CloudListRequest {
                        scope: CloudListScope::Completed,
                        cursor: cursor.clone(),
                    },
                )
                .await
            {
                Ok(page) => page,
                Err(_) => break,
            };
            if self.fence(expected, epoch).is_err() {
                break;
            }
            for record in page.tasks {
                if wanted.iter().any(|task| task.task_id == record.task_id) {
                    found.insert(record.task_id.clone(), record.state);
                }
            }
            match page.next_cursor {
                None => break,
                Some(token) => {
                    if !seen.insert(token.clone()) {
                        break;
                    }
                    cursor = Some(token);
                }
            }
        }
        found
    }

    fn publish(
        &self,
        expected: &str,
        epoch: u64,
        generation: u64,
        result: Result<Collected, DomainError>,
    ) -> Result<(), DomainError> {
        let mut inner = self.inner.lock().unwrap();
        let Some(runtime) = inner.runtime.as_mut().filter(|runtime| {
            runtime.session_id == expected
                && runtime.epoch == epoch
                && runtime.generation == generation
        }) else {
            return Ok(());
        };
        match &result {
            Ok(collected) => {
                runtime.unavailable = false;
                runtime.active.clone_from(&collected.active);
                runtime.unresolved.clone_from(&collected.unresolved);
                runtime.tar_tasks.clone_from(&collected.tar_tasks);
                runtime.completed_count = runtime
                    .completed_count
                    .saturating_add(collected.resolved_completed);
                runtime.failed_count = runtime
                    .failed_count
                    .saturating_add(collected.resolved_failed);
                runtime.total_bytes = collected
                    .active
                    .iter()
                    .filter_map(|task| task.size_bytes)
                    .sum();
                runtime.transferred_bytes = collected
                    .active
                    .iter()
                    .filter_map(|task| {
                        task.size_bytes.map(|size| {
                            size.saturating_mul(u64::from(task.progress_permille)) / 1000
                        })
                    })
                    .sum();
            }
            Err(DomainError::SessionChanged) => return Ok(()),
            Err(_) => {
                runtime.unavailable = true;
            }
        }
        runtime.revision += 1;
        let snapshot = runtime.snapshot();
        send_snapshot(runtime, snapshot);
        match result {
            Err(DomainError::SessionChanged) => Ok(()),
            other => other.map(|_| ()),
        }
    }

    fn spawn_loop(self: &Arc<Self>, expected: String) {
        let service = self.clone();
        tokio::spawn(async move {
            loop {
                let (generation, deadline) = {
                    let mut inner = service.inner.lock().unwrap();
                    let Some(runtime) = inner
                        .runtime
                        .as_mut()
                        .filter(|runtime| runtime.session_id == expected)
                    else {
                        return;
                    };
                    if !runtime.polling
                        || runtime.subscribers.is_empty()
                        || !runtime.has_non_terminal()
                    {
                        runtime.loop_running = false;
                        return;
                    }
                    (runtime.generation, runtime.next_tick_ms)
                };
                if service.clock.sleep_until(deadline).await.is_err() {
                    break;
                }
                if matches!(
                    service.refresh(&expected).await,
                    Err(DomainError::SessionChanged)
                ) {
                    break;
                }
                {
                    let mut inner = service.inner.lock().unwrap();
                    let Some(runtime) = inner.runtime.as_mut().filter(|runtime| {
                        runtime.session_id == expected && runtime.generation == generation
                    }) else {
                        return;
                    };
                    if !runtime.polling
                        || runtime.subscribers.is_empty()
                        || !runtime.has_non_terminal()
                    {
                        runtime.loop_running = false;
                        return;
                    }
                    runtime.next_tick_ms = service.clock.now_ms().saturating_add(POLL_INTERVAL_MS);
                }
                tokio::task::yield_now().await;
            }
            let mut inner = service.inner.lock().unwrap();
            if let Some(runtime) = inner
                .runtime
                .as_mut()
                .filter(|runtime| runtime.session_id == expected)
            {
                runtime.loop_running = false;
            }
        });
    }

    pub async fn list_entries(
        &self,
        expected: &str,
        input: ArchiveListInput,
    ) -> Result<ArchiveListing, DomainError> {
        if !valid_token(&input.archive_file_id)
            || input.archive_file_id.len() > 256
            || input
                .cursor
                .as_ref()
                .is_some_and(|value| !valid_token(value) || value.len() > 512)
            || (!input.inner_path.is_empty() && safe_entry_path(&input.inner_path).is_none())
        {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_archive(expected, ARCHIVE_LIST_OPERATION)?;
        let remote = self.archive_remote()?;
        let account = self.account(expected, epoch)?;
        self.fence(expected, epoch)?;
        let page: ArchivePage = remote
            .list_entries(
                &account,
                ports::ArchiveListRequest {
                    archive_file_id: input.archive_file_id,
                    inner_path: input.inner_path,
                    cursor: input.cursor,
                    password: input.password,
                },
            )
            .await?;
        self.fence(expected, epoch)?;
        // Malicious entry paths never reach the UI.
        let entries = page
            .entries
            .into_iter()
            .filter_map(|mut entry| {
                entry.path = safe_entry_path(&entry.path)?;
                Some(entry)
            })
            .collect();
        Ok(ArchiveListing {
            archive_name: page.archive_name,
            encrypted: page.encrypted,
            entries,
            next_cursor: page.next_cursor,
        })
    }

    pub async fn issue_operation_id(
        &self,
        expected: &str,
        input: ArchiveIssueInput,
    ) -> Result<OperationId, DomainError> {
        if !valid_token(&input.archive_file_id) || !valid_token(&input.target_folder_id) {
            return Err(DomainError::InvalidInput);
        }
        let paths = selection(&input.selected_paths)?;
        let epoch = self.require_archive(expected, ARCHIVE_EXTRACT_OPERATION)?;
        let ledger = self.ledger()?;
        let account = self.account(expected, epoch)?;
        let now = self.clock.now_ms();
        let request_digest =
            extract_digest(&input.archive_file_id, &input.target_folder_id, &paths);
        let operation_id = OperationId(format!(
            "extract-{}",
            random_tag(&[expected, &input.archive_file_id, &now.to_string()])
        ));
        let submission = Submission {
            account,
            operation_id: operation_id.clone(),
            kind: OperationKind::Extract,
            request_id: format!("archive-{}", random_tag(&[&operation_id.0])),
            key: input.archive_file_id,
            digest: request_digest,
            status: SubmissionStatus::Pending,
            attempts: 0,
            remote_ids: Vec::new(),
            extract_id: None,
            created_at: now,
            updated_at: now,
        };
        match Self::ledger_call(&ledger, move |store| store.issue_operation(&submission)).await? {
            IssueOutcome::Inserted => Ok(operation_id),
            IssueOutcome::Replayed(_) | IssueOutcome::Conflict => Err(DomainError::RequestConflict),
        }
    }

    pub async fn start_extract(
        &self,
        expected: &str,
        input: ExtractInput,
    ) -> Result<ExtractStart, DomainError> {
        if !valid_token(&input.operation_id.0)
            || !valid_token(&input.archive_file_id)
            || !valid_token(&input.target_folder_id)
        {
            return Err(DomainError::InvalidInput);
        }
        let paths = selection(&input.selected_paths)?;
        let request_digest =
            extract_digest(&input.archive_file_id, &input.target_folder_id, &paths);
        let epoch = self.require_archive(expected, ARCHIVE_EXTRACT_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.archive_remote()?;
        let account = self.account(expected, epoch)?;
        // Serializes submit decisions in-process: a duplicate call re-reads the
        // row after the first call has recorded its provider outcome.
        let _submit = self.extract_lock.lock().await;
        let row = Self::ledger_call(&ledger, {
            let (account, operation) = (account.clone(), input.operation_id.clone());
            move |store| store.get_operation(&account, &operation)
        })
        .await?
        .ok_or(DomainError::TaskNotFound)?;
        if row.kind != OperationKind::Extract
            || row.key != input.archive_file_id
            || row.digest != request_digest
        {
            return Err(DomainError::RequestConflict);
        }
        let start = |row: &Submission, state: ArchiveExtractState, extract_id: Option<String>| {
            ExtractStart {
                operation_id: row.operation_id.clone(),
                extract_id,
                state,
            }
        };
        match row.status {
            SubmissionStatus::Confirmed => {
                return Ok(start(
                    &row,
                    ArchiveExtractState::Extracting,
                    row.extract_id.clone(),
                ));
            }
            SubmissionStatus::OutcomeUnknown => {
                return Ok(start(
                    &row,
                    ArchiveExtractState::OutcomeUnknown,
                    row.extract_id.clone(),
                ));
            }
            SubmissionStatus::Failed => {
                return Ok(start(&row, ArchiveExtractState::FailedCorrupted, None));
            }
            SubmissionStatus::Pending => {}
        }
        self.fence(expected, epoch)?;
        let request = ports::ExtractRequest {
            operation: row.operation_id.clone(),
            archive_file_id: input.archive_file_id,
            target_folder_id: input.target_folder_id,
            selected_paths: paths,
            password: input.password,
        };
        let result = remote.start_extract(&account, request).await;
        // Late replies after a session switch stay pending for reconciliation.
        self.fence(expected, epoch)?;
        match result {
            Ok(receipt) => {
                let mut next = row.clone();
                next.status = SubmissionStatus::Confirmed;
                next.extract_id = Some(receipt.extract_id.clone());
                next.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, next, SubmissionStatus::Pending, 0)
                    .await?;
                Ok(ExtractStart {
                    operation_id: row.operation_id,
                    extract_id: Some(receipt.extract_id),
                    state: ArchiveExtractState::Extracting,
                })
            }
            Err(DomainError::OutcomeUnknown) => {
                let mut next = row.clone();
                next.status = SubmissionStatus::OutcomeUnknown;
                next.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, next, SubmissionStatus::Pending, 0)
                    .await?;
                Ok(ExtractStart {
                    operation_id: row.operation_id,
                    extract_id: None,
                    state: ArchiveExtractState::OutcomeUnknown,
                })
            }
            // Explicit rejection had no side effect; the row stays pending so
            // the user may retry the same operation with a corrected password.
            Err(error) => Err(error),
        }
    }

    pub async fn get_extract_status(
        &self,
        expected: &str,
        operation_id: &OperationId,
    ) -> Result<ExtractStatusView, DomainError> {
        if !valid_token(&operation_id.0) {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_archive(expected, ARCHIVE_STATUS_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.archive_remote()?;
        let account = self.account(expected, epoch)?;
        let mut row = Self::ledger_call(&ledger, {
            let (account, operation) = (account.clone(), operation_id.clone());
            move |store| store.get_operation(&account, &operation)
        })
        .await?
        .ok_or(DomainError::TaskNotFound)?;
        if row.kind != OperationKind::Extract {
            return Err(DomainError::TaskNotFound);
        }
        self.fence(expected, epoch)?;
        let status: Result<ExtractStatus, DomainError> =
            remote.get_extract_status(&account, operation_id).await;
        self.fence(expected, epoch)?;
        let status = match status {
            Ok(status) => status,
            Err(DomainError::TaskNotFound) => ExtractStatus {
                state: ArchiveExtractState::OutcomeUnknown,
                completed_count: 0,
                total_count: 0,
            },
            Err(error) => return Err(error),
        };
        let previous = row.status;
        let extract_id = row.extract_id.clone();
        // The ledger records submission outcomes; a task that fails after the
        // provider accepted it stays confirmed here and reports failure in the view.
        let next_status = match status.state {
            ArchiveExtractState::Extracting | ArchiveExtractState::Completed => {
                Some(SubmissionStatus::Confirmed)
            }
            ArchiveExtractState::FailedWrongPassword | ArchiveExtractState::FailedCorrupted => {
                Some(SubmissionStatus::Failed)
            }
            ArchiveExtractState::OutcomeUnknown => Some(SubmissionStatus::OutcomeUnknown),
        };
        if let Some(status) = next_status
            && status != previous
            && matches!(
                previous,
                SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown
            )
        {
            row.status = status;
            row.updated_at = self.clock.now_ms();
            let attempt = row.attempts;
            let _ = Self::ledger_call(&ledger, move |store| {
                store.update_operation(&row, previous, attempt)
            })
            .await;
        }
        Ok(ExtractStatusView {
            state: status.state,
            completed_count: status.completed_count,
            total_count: status.total_count,
            extract_id,
        })
    }
}

fn runtime_locked<'a>(inner: &'a mut Inner, expected: &str, epoch: u64) -> &'a mut Runtime {
    let replace = inner
        .runtime
        .as_ref()
        .is_none_or(|runtime| runtime.session_id != expected || runtime.epoch != epoch);
    if replace {
        inner.next_generation += 1;
        let generation = inner.next_generation;
        inner.runtime = Some(Runtime::new(expected.to_string(), epoch, generation));
    }
    inner.runtime.as_mut().unwrap()
}

fn send_snapshot(runtime: &mut Runtime, snapshot: CloudSnapshot) {
    runtime.subscribers.retain(|sender| {
        match sender.try_send(CloudEvent::Snapshot(snapshot.clone())) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => true,
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    });
}

fn emit_snapshot(runtime: &mut Runtime) {
    let snapshot = runtime.snapshot();
    send_snapshot(runtime, snapshot);
}

fn view_of(record: CloudTaskRecord) -> CloudTaskView {
    CloudTaskView {
        task_id: record.task_id,
        kind: record.kind,
        state: record.state,
        file_name: record.file_name,
        size_bytes: record.size_bytes,
        progress_permille: record.progress_permille.min(1000),
        error_code: record.error_code,
    }
}

fn count_resolved(state: &CloudTaskState, completed: &mut u32, failed: &mut u32) {
    match state {
        CloudTaskState::Completed => *completed = completed.saturating_add(1),
        CloudTaskState::Failed | CloudTaskState::Removed => {
            *failed = failed.saturating_add(1);
        }
        _ => {}
    }
}

fn stable_code(error: DomainError) -> &'static str {
    match error {
        DomainError::NetworkFailed => "network_failed",
        DomainError::DriveTimeout => "network_failed",
        DomainError::UnsupportedCapability => "unsupported_capability",
        DomainError::TaskNotFound => "task_not_found",
        DomainError::PaginationLimit => "pagination_limit",
        _ => "cloud_poll_failed",
    }
}

fn replayed_admission(existing: Submission) -> CloudAdmission {
    let task_id = if existing.status == SubmissionStatus::Confirmed {
        existing.remote_ids.first().cloned().map(CloudTaskId)
    } else {
        None
    };
    let error = match existing.status {
        SubmissionStatus::Confirmed => None,
        SubmissionStatus::Failed => Some(DomainError::OutcomeUnknown),
        SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown => {
            Some(DomainError::OutcomeUnknown)
        }
    };
    CloudAdmission {
        operation_id: existing.operation_id,
        task_id,
        error,
    }
}

fn tar_state(status: SubmissionStatus) -> TarTaskState {
    match status {
        SubmissionStatus::Pending => TarTaskState::Pending,
        SubmissionStatus::Confirmed => TarTaskState::Confirmed,
        SubmissionStatus::Failed => TarTaskState::Failed,
        SubmissionStatus::OutcomeUnknown => TarTaskState::OutcomeUnknown,
    }
}

fn validate_create(input: &CloudCreateInput) -> Result<(), DomainError> {
    if !valid_token(&input.request_id)
        || input.request_id.len() > 128
        || input.lines.is_empty()
        || input.lines.len() > MAX_CLOUD_LINES
        || input
            .target_folder_id
            .as_ref()
            .is_some_and(|id| !valid_token(id) || id.len() > 1024)
    {
        return Err(DomainError::InvalidInput);
    }
    let mut indices = HashSet::new();
    for line in &input.lines {
        if line.index >= MAX_CLOUD_LINES as u32
            || !indices.insert(line.index)
            || !valid_token(&line.operation_id.0)
            || line.operation_id.0.len() > 128
        {
            return Err(DomainError::InvalidInput);
        }
        match line.kind {
            CloudTaskKind::Torrent => {
                if line.text.is_some()
                    || line
                        .torrent_display_name
                        .as_ref()
                        .is_none_or(|name| name.trim().is_empty() || name.chars().count() > 256)
                {
                    return Err(DomainError::InvalidInput);
                }
            }
            CloudTaskKind::Url | CloudTaskKind::Magnet => {
                let Some(text) = line.text.as_ref() else {
                    return Err(DomainError::InvalidInput);
                };
                if text.trim().is_empty()
                    || text.chars().count() > 4096
                    || text.chars().any(char::is_control)
                    || line.torrent_display_name.is_some()
                {
                    return Err(DomainError::InvalidInput);
                }
            }
        }
    }
    Ok(())
}

fn line_digest(line: &CloudCreateLine, target: Option<&str>) -> String {
    let payload = match line.kind {
        CloudTaskKind::Torrent => format!(
            "torrent\u{1f}{}",
            line.torrent_display_name.as_deref().unwrap_or_default()
        ),
        CloudTaskKind::Url | CloudTaskKind::Magnet => format!(
            "link\u{1f}{}",
            line.text
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        ),
    };
    format!(
        "cloud:{}",
        digest(&[payload.as_str(), target.unwrap_or_default()])
    )
}

fn selection(paths: &[String]) -> Result<Vec<String>, DomainError> {
    if paths.is_empty() || paths.len() > MAX_ARCHIVE_PATHS {
        return Err(DomainError::InvalidInput);
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let safe = safe_entry_path(path).ok_or(DomainError::InvalidInput)?;
        if safe != *path {
            return Err(DomainError::InvalidInput);
        }
        if seen.insert(safe.clone()) {
            out.push(safe);
        }
    }
    Ok(out)
}

fn extract_digest(archive: &str, target: &str, paths: &[String]) -> String {
    let mut sorted: Vec<&str> = paths.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    format!(
        "extract:{}",
        digest(&[archive, target, &sorted.join("\u{1f}")])
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_rejects_traversal_and_duplicates() {
        assert!(selection(&["a/../b".into()]).is_err());
        assert!(selection(&["/abs".into()]).is_err());
        assert!(selection(&["a\\\\b".into()]).is_err());
        let paths = selection(&["a/b".into(), "a/b".into(), "c".into()]).unwrap();
        assert_eq!(paths, vec!["a/b".to_string(), "c".to_string()]);
    }

    #[test]
    fn line_digest_ignores_nothing_private() {
        let line = CloudCreateLine {
            index: 0,
            kind: CloudTaskKind::Url,
            text: Some("https://example.com/a.bin".into()),
            torrent_display_name: None,
            operation_id: OperationId("op-1".into()),
        };
        let digest = line_digest(&line, None);
        assert!(digest.starts_with("cloud:"));
        assert!(!digest.contains("example"));
    }
}

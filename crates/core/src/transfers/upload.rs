use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_domain::{
    drive::{EntryCategory, EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
    transfers::{
        OperationId, PrivatePath, SourceFingerprint, SourceGrantId, StagingState, TransferId,
        TransferRequestRecord, TransferState, TransferTask, UploadAdmission, UploadAdmissionItem,
        UploadCandidate, UploadCandidateKind, UploadId, UploadReceipt, UploadTaskRecord,
    },
};
use tokio::sync::{mpsc, oneshot};

use crate::{capability::CapabilityService, drive::DriveService, session::SessionService};

use super::ports::{InsertOutcome, TransferFuture};
use super::state::{MAX_FOLDER_DEPTH, MAX_FOLDER_FILES, PROGRESS_TICK_MS, sanitize_segment};
use super::{
    Engine, EngineCommand, Runtime, TransferService, TransferUpdate, WorkerReport, random_tag,
    stable_code, store_call, valid_key,
};

pub const UPLOAD_ENQUEUE_OPERATION: &str = "transfer.upload.enqueue";
pub const UPLOAD_RESULT_OPERATION: &str = "transfer.upload.result";
const MAX_SOURCE_BYTES: u64 = 1 << 40;

pub struct UploadInput {
    pub request_id: String,
    pub grants: Vec<SourceGrantId>,
    pub target: Option<EntryId>,
}

#[derive(Clone)]
pub struct ResolvedUpload {
    pub path: PrivatePath,
    pub fingerprint: SourceFingerprint,
    pub name: String,
    pub relative_dir: String,
}

pub trait SourceGrants: Send + Sync {
    fn resolve(
        &self,
        session: &str,
        grant: &SourceGrantId,
    ) -> Result<(UploadCandidate, Vec<ResolvedUpload>, u32), DomainError>;
    fn consume(&self, session: &str, grants: &[SourceGrantId]);
    fn fingerprint<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, SourceFingerprint>;
    fn hash<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, String>;
    fn hash_with_control<'a>(
        &'a self,
        path: &'a PrivatePath,
        cancel: Arc<AtomicBool>,
        on_progress: Arc<dyn Fn(u64) + Send + Sync>,
    ) -> TransferFuture<'a, String> {
        let _ = (cancel, on_progress);
        self.hash(path)
    }
    fn read<'a>(
        &'a self,
        path: &'a PrivatePath,
        offset: u64,
        len: usize,
    ) -> TransferFuture<'a, Vec<u8>>;
}

#[derive(Clone, Debug)]
pub struct UploadTarget {
    pub folder: Option<EntryId>,
    pub folder_group: String,
    pub relative_dir: String,
    pub name: String,
}

#[derive(Clone, Copy)]
pub enum UploadPlan {
    InstantHit,
    Whole,
    Parts { part_bytes: usize },
}

#[derive(Clone)]
pub struct UploadCheckpoint {
    pub next_offset: u64,
    pub part_bytes: usize,
    pub session: String,
}

pub struct UploadWrite<'a> {
    pub operation: &'a OperationId,
    pub target: &'a UploadTarget,
    pub size: u64,
    pub hash: &'a str,
}

pub struct UploadPart<'a> {
    pub offset: u64,
    pub bytes: Vec<u8>,
    pub session: Option<&'a str>,
    pub last: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UploadResult {
    Confirmed(UploadReceipt),
    Unknown,
    Failed {
        retryable: bool,
    },
    /// The adapter can prove the original operation did not complete.
    Absent,
}

pub trait UploadRemote: Send + Sync {
    fn probe_instant<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadPlan>;
    fn commit_instant<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadReceipt>;
    fn upload_whole<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        bytes: Vec<u8>,
    ) -> TransferFuture<'a, UploadReceipt>;
    fn upload_part<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        part: UploadPart<'a>,
    ) -> TransferFuture<'a, (String, u64, Option<UploadReceipt>)>;
    fn get_upload_result<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, UploadResult>;
}

#[derive(Clone)]
pub struct UploadAssembly {
    pub source: Arc<dyn SourceGrants>,
    pub remote: Arc<dyn UploadRemote>,
    pub drive: Arc<DriveService>,
}

pub(super) enum WorkerOutcome {
    Completed(UploadReceipt),
    Stopped,
    Failed(DomainError),
    SourceUnavailable,
}

async fn target_label(
    drive: &DriveService,
    session: &str,
    target: Option<&EntryId>,
) -> Result<String, DomainError> {
    let Some(target) = target else {
        return Ok("根目录".into());
    };
    let entry = drive.get_entry(session, target).await?.entry;
    if entry.kind != EntryKind::Folder {
        return Err(DomainError::InvalidInput);
    }
    sanitize_segment(&entry.name).ok_or(DomainError::DriveInvalidResponse)
}

impl TransferService {
    pub fn with_upload_session<T>(
        &self,
        expected: &str,
        epoch: u64,
        issue: impl FnOnce() -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| issue())
    }

    pub fn require_upload(&self, expected: &str, operation: &str) -> Result<u64, DomainError> {
        let epoch = self
            .session
            .with_committed_account(expected, None, |epoch, _| Ok(epoch))?;
        if self.upload.is_none() {
            return Err(DomainError::UnsupportedCapability);
        }
        self.capability.require_enabled(operation)?;
        Ok(epoch)
    }

    pub async fn enqueue_upload(
        &self,
        expected: &str,
        input: UploadInput,
    ) -> Result<UploadAdmission, DomainError> {
        if !valid_key(&input.request_id)
            || input.request_id.len() > 128
            || input.grants.is_empty()
            || input.grants.len() > MAX_FOLDER_FILES
            || input
                .grants
                .iter()
                .any(|id| id.0.len() > 128 || !valid_key(&id.0))
            || input
                .target
                .as_ref()
                .is_some_and(|id| id.0.len() > 1024 || !valid_key(&id.0))
        {
            return Err(DomainError::InvalidInput);
        }
        let _admission = self.admission.lock().await;
        let epoch = self.require_upload(expected, UPLOAD_ENQUEUE_OPERATION)?;
        let upload = self
            .upload
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let store = self.store()?;
        let account = self
            .session
            .with_committed_account(expected, Some(epoch), |_, scope| Ok(scope.clone()))?;
        let mut grants = input.grants;
        let mut seen = std::collections::HashSet::new();
        grants.retain(|id| seen.insert(id.clone()));
        let mut sorted: Vec<_> = grants.iter().map(|id| id.0.as_str()).collect();
        sorted.sort_unstable();
        let canonical = serde_json::to_vec(&(input.target.as_ref().map(|id| &id.0), sorted))
            .map_err(|_| DomainError::InvalidInput)?;
        let digest = canonical.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
        let digest = format!("upload:{digest:016x}");
        let request = input.request_id;
        let replay = store_call(&store, {
            let (account, request) = (account.clone(), request.clone());
            move |store| store.find_request(&account, &request)
        })
        .await?;
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        if let Some(existing) = replay {
            if existing.request_digest != digest {
                return Err(DomainError::RequestConflict);
            }
            let replay =
                store_call(&store, move |store| store.replay_upload(&account, &request)).await?;
            self.session
                .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
            return Ok(replay);
        }
        self.snapshot(expected).await?;
        let label = target_label(&upload.drive, expected, input.target.as_ref()).await?;
        let now = self.clock.unix_ms();
        let mut admission = UploadAdmission {
            request_id: request.clone(),
            items: Vec::new(),
            expanded_file_count: 0,
            empty_directory_count: 0,
        };
        let mut tasks = Vec::new();
        let mut expanded = 0;
        for grant in &grants {
            let (candidate, files, empty) = match upload.source.resolve(expected, grant) {
                Ok(source) => source,
                Err(error) => {
                    admission.items.push(rejected(
                        UploadCandidate {
                            source_grant_id: grant.clone(),
                            kind: UploadCandidateKind::File,
                            display_name: "未授权的来源".into(),
                            relative_dir: String::new(),
                            file_count: 0,
                            total_bytes: 0,
                        },
                        error,
                    ));
                    continue;
                }
            };
            admission.expanded_file_count = admission
                .expanded_file_count
                .saturating_add(candidate.file_count);
            admission.empty_directory_count = admission.empty_directory_count.saturating_add(empty);
            if expanded + files.len() > MAX_FOLDER_FILES {
                admission
                    .items
                    .push(rejected(candidate, DomainError::UploadLimitExceeded));
                continue;
            }
            expanded += files.len();
            if files.is_empty() {
                admission.items.push(UploadAdmissionItem {
                    candidate,
                    upload_id: None,
                    error_code: None,
                    empty_directory: true,
                });
                continue;
            }
            for (index, file) in files.into_iter().enumerate() {
                let item = UploadCandidate {
                    kind: UploadCandidateKind::File,
                    display_name: file.name.clone(),
                    relative_dir: file.relative_dir.clone(),
                    file_count: 1,
                    total_bytes: file.fingerprint.size_bytes,
                    source_grant_id: grant.clone(),
                };
                if file.fingerprint.size_bytes > MAX_SOURCE_BYTES {
                    admission
                        .items
                        .push(rejected(item, DomainError::UploadLimitExceeded));
                    continue;
                }
                if sanitize_segment(&file.name).as_deref() != Some(file.name.as_str())
                    || !valid_relative(&file.relative_dir)
                {
                    admission
                        .items
                        .push(rejected(item, DomainError::InvalidInput));
                    continue;
                }
                let key = format!("{}:{index}", grant.0);
                let token = random_tag(&[expected, &request, &key]);
                let id = TransferId(format!("u-{token}"));
                tasks.push(UploadTaskRecord {
                    transfer_id: id.clone(),
                    account: account.clone(),
                    request_id: request.clone(),
                    item_key: key,
                    grant_id: grant.clone(),
                    source: file.path,
                    fingerprint: file.fingerprint,
                    target: input.target.clone(),
                    target_label: label.clone(),
                    relative_dir: file.relative_dir,
                    name: file.name,
                    operation: OperationId(format!("upload-{token}")),
                    state: TransferState::Queued,
                    bytes: 0,
                    attempt: 0,
                    error: None,
                    created_at: now,
                    completed_at: None,
                    receipt: None,
                    needs_reprobe: false,
                });
                admission.items.push(UploadAdmissionItem {
                    candidate: item,
                    upload_id: Some(UploadId(id.0)),
                    error_code: None,
                    empty_directory: false,
                });
            }
        }
        let header = TransferRequestRecord {
            account_scope: account.clone(),
            request_id: request.clone(),
            request_digest: digest,
            created_at_ms: now,
            items: Vec::new(),
        };
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        let inserted = store_call(&store, {
            let (result, tasks) = (admission.clone(), tasks.clone());
            move |store| store.admit_upload(&header, &result, &tasks)
        })
        .await?;
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        match inserted {
            InsertOutcome::Conflict => return Err(DomainError::RequestConflict),
            InsertOutcome::Replayed(_) => {
                return store_call(&store, move |store| store.replay_upload(&account, &request))
                    .await;
            }
            InsertOutcome::Inserted => {}
        }
        upload.source.consume(expected, &grants);
        self.request(|reply| EngineCommand::RegisterUploads {
            expected: expected.to_string(),
            epoch,
            tasks,
            reply,
        })
        .await?;
        Ok(admission)
    }

    pub async fn reconcile_upload(
        &self,
        expected: &str,
        id: TransferId,
    ) -> Result<(UploadTaskRecord, UploadResult), DomainError> {
        if !valid_key(&id.0) {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_upload(expected, UPLOAD_RESULT_OPERATION)?;
        self.store()?;
        let record = self
            .request(|reply| EngineCommand::ReconcileUpload {
                expected: expected.into(),
                id: id.clone(),
                outcome: None,
                reply,
            })
            .await?;
        if let Some(receipt) = record.receipt.clone() {
            return Ok((record, UploadResult::Confirmed(receipt)));
        }
        let remote = &self
            .upload
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?
            .remote;
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        let outcome = remote
            .get_upload_result(&record.account, &record.operation)
            .await;
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        let outcome = match outcome? {
            UploadResult::Absent => UploadResult::Failed { retryable: true },
            UploadResult::Confirmed(receipt) => UploadResult::Confirmed(validate_receipt(receipt)?),
            result => result,
        };
        let record = self
            .request(|reply| EngineCommand::ReconcileUpload {
                expected: expected.into(),
                id,
                outcome: Some((record.attempt, record.operation, outcome.clone())),
                reply,
            })
            .await?;
        Ok((record, outcome))
    }
}

fn valid_relative(relative: &str) -> bool {
    relative.is_empty()
        || (relative.split('/').count() <= MAX_FOLDER_DEPTH
            && relative
                .split('/')
                .all(|segment| sanitize_segment(segment).as_deref() == Some(segment)))
}

fn rejected(candidate: UploadCandidate, error: DomainError) -> UploadAdmissionItem {
    UploadAdmissionItem {
        candidate,
        upload_id: None,
        error_code: Some(stable_code(error).into()),
        empty_directory: false,
    }
}

impl Runtime {
    pub(super) fn from_upload(record: UploadTaskRecord, now: u64) -> Self {
        let task = TransferTask {
            transfer_id: record.transfer_id.clone(),
            account_scope: record.account.clone(),
            request_id: String::new(),
            source_entry_id: EntryId(String::new()),
            source_identity: String::new(),
            display_name: record
                .receipt
                .as_ref()
                .map_or_else(|| record.name.clone(), |receipt| receipt.final_name.clone()),
            category: EntryCategory::Other,
            relative_dir: record.relative_dir.clone(),
            total_bytes: Some(record.fingerprint.size_bytes),
            transferred_bytes: record.bytes,
            state: record.state,
            staging_state: StagingState::None,
            staging: None,
            destination_path: PrivatePath(String::new()),
            destination_label: record.target_label.clone(),
            commit: None,
            final_file: None,
            removal_intent: false,
            error_code: record.error.clone(),
            created_at_ms: record.created_at,
            updated_at_ms: record.created_at,
            completed_at_ms: record.completed_at,
        };
        let mut runtime = Self::new(task, now);
        runtime.upload = Some(record);
        runtime
    }

    fn apply_upload(&mut self, record: UploadTaskRecord) {
        self.task.state = record.state;
        self.task.transferred_bytes = record.bytes;
        self.task.completed_at_ms = record.completed_at;
        self.task.error_code.clone_from(&record.error);
        if let Some(receipt) = &record.receipt {
            self.task.display_name.clone_from(&receipt.final_name);
        }
        self.upload = Some(record);
    }
}

impl Engine {
    pub(super) async fn register_uploads(
        &mut self,
        expected: &str,
        epoch: u64,
        tasks: Vec<UploadTaskRecord>,
    ) -> Result<(), DomainError> {
        self.ensure_session(expected).await?;
        self.fence(expected, Some(epoch))?;
        for record in tasks {
            let id = record.transfer_id.clone();
            let runtime = Runtime::from_upload(record, self.clock.now_ms());
            let view = runtime.view();
            self.scheduler.enqueue(id.clone());
            self.tasks.insert(id, runtime);
            self.emit(TransferUpdate::Task(view));
        }
        self.pump().await;
        Ok(())
    }

    pub(super) async fn save_upload(
        &mut self,
        mut next: UploadTaskRecord,
    ) -> Result<(), DomainError> {
        let runtime = self
            .tasks
            .get_mut(&next.transfer_id)
            .ok_or(DomainError::TransferNotFound)?;
        let previous = runtime
            .upload
            .as_ref()
            .ok_or(DomainError::TransferNotFound)?;
        if matches!(next.state, TransferState::Completed) {
            next.completed_at = Some(self.clock.unix_ms());
        }
        let (state, attempt) = (previous.state, previous.attempt);
        store_call(&self.store, {
            let next = next.clone();
            move |store| store.save_upload(&next, state, attempt)
        })
        .await?;
        runtime.apply_upload(next);
        Ok(())
    }

    pub(super) async fn recover_upload(
        &self,
        record: &mut UploadTaskRecord,
    ) -> Result<(), DomainError> {
        if record.state.is_active() || record.state == TransferState::Paused {
            let (previous, attempt) = (record.state, record.attempt);
            record.state = TransferState::Paused;
            record.needs_reprobe = true;
            record.error = Some("restarted".into());
            store_call(&self.store, {
                let record = record.clone();
                move |store| store.save_upload(&record, previous, attempt)
            })
            .await?;
        }
        Ok(())
    }

    pub(super) async fn start_upload(&mut self, id: &TransferId) {
        let Some(mut record) = self
            .tasks
            .get(id)
            .and_then(|runtime| runtime.upload.clone())
        else {
            self.scheduler.release_slot();
            return;
        };
        let Some((assembly, current)) = self.upload.clone().zip(self.current.as_ref()) else {
            self.scheduler.release_slot();
            return;
        };
        let attempt = self
            .attempts
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        record.attempt = attempt;
        record.state = TransferState::Running;
        record.error = None;
        let fence = UploadFence {
            session: self.session.clone(),
            capability: self.capability.clone(),
            expected: current.session_id.clone(),
            epoch: current.epoch,
        };
        if let Err(error) = self.save_upload(record.clone()).await {
            self.fail_runtime(id, error).await;
            return;
        }
        let (tx, stop) = mpsc::channel(1);
        let runtime = self.tasks.get_mut(id).unwrap();
        runtime.attempt = attempt;
        runtime.stop = Some(tx);
        runtime.speed = None;
        runtime.speed_window = (self.clock.now_ms(), record.bytes);
        let checkpoint = runtime.upload_checkpoint.clone();
        let view = runtime.view();
        self.emit(TransferUpdate::Task(view));
        let worker = UploadWorker {
            record,
            assembly,
            fence,
            reports: self.reports.clone(),
            stop,
            checkpoint,
        };
        let handle = tokio::spawn(worker.run());
        self.workers.lock().unwrap().insert(attempt, handle);
    }

    pub(super) async fn control_upload(
        &mut self,
        action: super::ControlAction,
        id: &TransferId,
    ) -> Result<bool, DomainError> {
        use super::ControlAction::{Cancel, Pause, Resume, Retry};
        use TransferState::{Failed, Paused, Pausing, Queued, Removed, Running};
        let runtime = &self.tasks[id];
        let mut next = runtime.upload.clone().unwrap();
        let mut reset_checkpoint = false;
        match (action, next.state) {
            (Pause, Queued) => next.state = Paused,
            (Cancel, Queued) => next.state = Removed,
            (Pause | Cancel, Running) => next.state = Pausing,
            (Cancel, Pausing) => {
                self.tasks.get_mut(id).unwrap().cancel_pending = true;
                return Ok(true);
            }
            (Resume, Paused)
                if next.error.as_deref() != Some("source_unreadable") || next.needs_reprobe =>
            {
                next.state = Queued;
                next.error = None;
            }
            (Retry, Failed)
                if matches!(
                    next.error.as_deref(),
                    Some(
                        "checkpoint_rejected"
                            | "network_failed"
                            | "source_unreadable"
                            | "storage_failed"
                            | "rate_limited"
                    )
                ) =>
            {
                next.state = Queued;
                next.error = None;
                if self.tasks[id].upload_checkpoint.is_none()
                    || self.tasks[id].task.error_code.as_deref() == Some("checkpoint_rejected")
                {
                    next.bytes = 0;
                    reset_checkpoint = true;
                }
            }
            _ => return Ok(false),
        }
        let state = next.state;
        self.save_upload(next).await?;
        let runtime = self.tasks.get_mut(id).unwrap();
        if reset_checkpoint {
            runtime.upload_checkpoint = None;
        }
        if state == Pausing {
            runtime.cancel_pending = action == Cancel;
            if let Some(stop) = &runtime.stop {
                let _ = stop.try_send(());
            }
        }
        if state == Queued {
            self.scheduler.enqueue(id.clone());
        } else {
            self.scheduler.remove_queued(id);
        }
        if state == Removed {
            self.tasks.remove(id);
            self.emit(TransferUpdate::Removed(id.clone()));
        } else {
            let view = runtime.view();
            self.emit(TransferUpdate::Task(view));
        }
        Ok(true)
    }

    pub(super) async fn remove_upload(&mut self, id: &TransferId) -> Result<(), DomainError> {
        let mut next = self.tasks[id].upload.clone().unwrap();
        next.state = TransferState::Removed;
        self.save_upload(next).await?;
        self.tasks.remove(id);
        self.emit(TransferUpdate::Removed(id.clone()));
        Ok(())
    }

    pub(super) async fn checkpoint_upload(
        &mut self,
        id: &TransferId,
        checkpoint: UploadCheckpoint,
    ) -> Result<(), DomainError> {
        let mut next = self.tasks[id].upload.clone().unwrap();
        next.bytes = checkpoint.next_offset;
        next.needs_reprobe = false;
        self.save_upload(next).await?;
        let runtime = self.tasks.get_mut(id).unwrap();
        runtime.upload_checkpoint = Some(checkpoint);
        let now = self.clock.now_ms();
        let (from, bytes) = runtime.speed_window;
        if now.saturating_sub(from) >= 1000 {
            runtime.speed = Some(
                runtime
                    .task
                    .transferred_bytes
                    .saturating_sub(bytes)
                    .saturating_mul(1000)
                    / (now - from),
            );
            runtime.speed_window = (now, runtime.task.transferred_bytes);
        }
        if now.saturating_sub(runtime.last_tick_ms) >= PROGRESS_TICK_MS {
            runtime.last_tick_ms = now;
            let view = runtime.view();
            self.emit(TransferUpdate::Task(view));
        }
        Ok(())
    }

    pub(super) async fn settle_upload(&mut self, id: &TransferId, outcome: WorkerOutcome) {
        let runtime = &self.tasks[id];
        let mut next = runtime.upload.clone().unwrap();
        match outcome {
            WorkerOutcome::Completed(receipt) => {
                next.state = if runtime.cancel_pending {
                    TransferState::Removed
                } else {
                    TransferState::Completed
                };
                next.bytes = next.fingerprint.size_bytes;
                next.receipt = Some(receipt);
                next.needs_reprobe = false;
            }
            WorkerOutcome::Stopped => {
                next.state = if runtime.cancel_pending {
                    TransferState::Removed
                } else {
                    TransferState::Paused
                };
            }
            WorkerOutcome::Failed(error) => {
                next.state = if runtime.cancel_pending {
                    TransferState::Removed
                } else {
                    TransferState::Failed
                };
                next.error = Some(stable_code(error).into());
            }
            WorkerOutcome::SourceUnavailable => {
                next.state = if runtime.cancel_pending {
                    TransferState::Removed
                } else {
                    TransferState::Paused
                };
                next.error = Some("source_unreadable".into());
            }
        }
        if let Err(error) = self.save_upload(next).await {
            self.fail_runtime(id, error).await;
            self.pump().await;
            return;
        }
        let runtime = self.tasks.get_mut(id).unwrap();
        runtime.attempt = 0;
        runtime.stop = None;
        runtime.speed = None;
        let update = if runtime.task.state == TransferState::Removed {
            self.tasks.remove(id);
            TransferUpdate::Removed(id.clone())
        } else {
            TransferUpdate::Task(runtime.view())
        };
        self.emit(update);
        self.scheduler.release_slot();
        self.pump().await;
    }

    pub(super) async fn reconcile_upload(
        &mut self,
        expected: &str,
        id: TransferId,
        outcome: Option<(u64, OperationId, UploadResult)>,
    ) -> Result<UploadTaskRecord, DomainError> {
        self.ensure_session(expected).await?;
        let mut current = self
            .tasks
            .get(&id)
            .and_then(|runtime| runtime.upload.clone())
            .ok_or(DomainError::TransferNotFound)?;
        if current.state == TransferState::Completed {
            return Ok(current);
        }
        if current.error.as_deref() != Some("outcome_unknown") {
            return Err(DomainError::InvalidInput);
        }
        if let Some((attempt, operation, outcome)) = outcome {
            if current.attempt != attempt || current.operation != operation {
                return Err(DomainError::RequestConflict);
            }
            match outcome {
                UploadResult::Confirmed(receipt) => {
                    current.state = TransferState::Completed;
                    current.receipt = Some(receipt);
                    current.bytes = current.fingerprint.size_bytes;
                    current.error = None;
                    current.needs_reprobe = false;
                }
                UploadResult::Failed { retryable } => {
                    current.error = Some(
                        if retryable {
                            "network_failed"
                        } else {
                            "file_failed"
                        }
                        .into(),
                    );
                    current.bytes = 0;
                }
                UploadResult::Unknown | UploadResult::Absent => return Ok(current),
            }
            self.save_upload(current).await?;
            let runtime = self.tasks.get_mut(&id).unwrap();
            runtime.upload_checkpoint = None;
            let result = runtime.upload.clone().unwrap();
            let view = runtime.view();
            self.emit(TransferUpdate::Task(view));
            return Ok(result);
        }
        Ok(current)
    }
}

struct UploadFence {
    session: Arc<SessionService>,
    capability: Arc<CapabilityService>,
    expected: String,
    epoch: u64,
}

impl UploadFence {
    async fn call<T>(
        &self,
        operation: &str,
        future: TransferFuture<'_, T>,
    ) -> Result<T, DomainError> {
        self.check()?;
        self.capability.require_enabled(operation)?;
        let result = future.await;
        self.check()?;
        result
    }

    fn check(&self) -> Result<(), DomainError> {
        self.session
            .with_committed_account(&self.expected, Some(self.epoch), |_, _| Ok(()))
    }
}

struct UploadWorker {
    record: UploadTaskRecord,
    assembly: UploadAssembly,
    fence: UploadFence,
    reports: mpsc::UnboundedSender<WorkerReport>,
    stop: mpsc::Receiver<()>,
    checkpoint: Option<UploadCheckpoint>,
}

impl UploadWorker {
    async fn run(mut self) {
        let status = match self.execute().await {
            Ok(receipt) => WorkerOutcome::Completed(receipt),
            Err(DomainError::Cancelled) => WorkerOutcome::Stopped,
            Err(DomainError::SourceUnreadable) if self.record.needs_reprobe => {
                WorkerOutcome::SourceUnavailable
            }
            Err(error) => WorkerOutcome::Failed(error),
        };
        let _ = self.reports.send(WorkerReport::UploadSettled {
            id: self.record.transfer_id,
            attempt: self.record.attempt,
            status,
        });
    }

    async fn execute(&mut self) -> Result<UploadReceipt, DomainError> {
        // Clone the immutable inputs so stop/checkpoint state stays independently mutable.
        let record = self.record.clone();
        let remote = self.assembly.remote.clone();
        let source = self.assembly.source.clone();
        self.check_stop()?;
        self.verify().await?;
        target_label(
            &self.assembly.drive,
            &self.fence.expected,
            record.target.as_ref(),
        )
        .await?;
        self.check_stop()?;
        let cancel = Arc::new(AtomicBool::new(false));
        let reports = self.reports.clone();
        let id = record.transfer_id.clone();
        let attempt = record.attempt;
        let on_progress: Arc<dyn Fn(u64) + Send + Sync> = Arc::new(move |bytes| {
            let _ = reports.send(WorkerReport::Progress {
                id: id.clone(),
                attempt,
                bytes,
            });
        });
        let mut hash_fut =
            source.hash_with_control(&record.source, Arc::clone(&cancel), on_progress);
        let hash = tokio::select! {
            res = &mut hash_fut => res?,
            _ = self.stop.recv() => {
                cancel.store(true, Ordering::Release);
                let _ = hash_fut.await;
                return Err(DomainError::Cancelled);
            }
        };
        self.verify().await?;
        let target = UploadTarget {
            folder: record.target,
            folder_group: format!("{}\u{1f}{}", record.request_id, record.grant_id.0),
            relative_dir: record.relative_dir,
            name: record.name,
        };
        let write = UploadWrite {
            operation: &record.operation,
            target: &target,
            size: record.fingerprint.size_bytes,
            hash: &hash,
        };
        let account = &record.account;
        let plan = match &self.checkpoint {
            Some(checkpoint) => UploadPlan::Parts {
                part_bytes: checkpoint.part_bytes,
            },
            None => {
                let plan = self
                    .fence
                    .call(
                        "transfer.upload.probe",
                        remote.probe_instant(account, &write),
                    )
                    .await?;
                if record.needs_reprobe {
                    match self
                        .fence
                        .call(
                            UPLOAD_RESULT_OPERATION,
                            remote.get_upload_result(account, &record.operation),
                        )
                        .await?
                    {
                        UploadResult::Confirmed(receipt) => return validate_receipt(receipt),
                        UploadResult::Unknown => return Err(DomainError::OutcomeUnknown),
                        UploadResult::Failed { .. } | UploadResult::Absent => {}
                    }
                }
                plan
            }
        };
        self.check_stop()?;
        match plan {
            UploadPlan::InstantHit => {
                self.verify().await?;
                self.check_stop()?;
                validate_receipt(
                    self.fence
                        .call(
                            "transfer.upload.complete",
                            remote.commit_instant(account, &write),
                        )
                        .await?,
                )
            }
            UploadPlan::Whole => {
                let len =
                    usize::try_from(write.size).map_err(|_| DomainError::UploadLimitExceeded)?;
                if len > 8 * 1024 * 1024 {
                    return Err(DomainError::DriveInvalidResponse);
                }
                let bytes = self.read_checked(0, len).await?;
                self.fence
                    .capability
                    .require_enabled("transfer.upload.put")?;
                validate_receipt(
                    self.fence
                        .call(
                            "transfer.upload.complete",
                            remote.upload_whole(account, &write, bytes),
                        )
                        .await?,
                )
            }
            UploadPlan::Parts { part_bytes } => {
                if part_bytes == 0 || part_bytes > 8 * 1024 * 1024 || write.size == 0 {
                    return Err(DomainError::DriveInvalidResponse);
                }
                let mut offset = self
                    .checkpoint
                    .as_ref()
                    .map_or(0, |value| value.next_offset);
                while offset < write.size {
                    let len = (write.size - offset).min(part_bytes as u64) as usize;
                    let bytes = self.read_checked(offset, len).await?;
                    let end = offset + len as u64;
                    if end == write.size {
                        self.fence
                            .capability
                            .require_enabled("transfer.upload.complete")?;
                    }
                    let part = UploadPart {
                        offset,
                        bytes,
                        last: end == write.size,
                        session: self.checkpoint.as_ref().map(|item| item.session.as_str()),
                    };
                    let (session, next_offset, receipt) = self
                        .fence
                        .call(
                            "transfer.upload.put",
                            remote.upload_part(account, &write, part),
                        )
                        .await?;
                    if end == write.size {
                        return validate_receipt(receipt.ok_or(DomainError::OutcomeUnknown)?);
                    }
                    if end != next_offset || session.is_empty() || receipt.is_some() {
                        return Err(DomainError::CheckpointRejected);
                    }
                    let checkpoint = UploadCheckpoint {
                        next_offset,
                        session,
                        part_bytes,
                    };
                    let (reply, ack) = oneshot::channel();
                    self.reports
                        .send(WorkerReport::UploadCheckpoint {
                            id: record.transfer_id.clone(),
                            attempt: record.attempt,
                            checkpoint: checkpoint.clone(),
                            reply,
                        })
                        .map_err(|_| DomainError::Cancelled)?;
                    if ack.await != Ok(true) {
                        return Err(DomainError::Cancelled);
                    }
                    self.checkpoint = Some(checkpoint);
                    offset = next_offset;
                }
                Err(DomainError::CheckpointRejected)
            }
        }
    }

    async fn verify(&self) -> Result<(), DomainError> {
        let now = self
            .assembly
            .source
            .fingerprint(&self.record.source)
            .await?;
        let original = &self.record.fingerprint;
        if now.size_bytes != original.size_bytes
            || now.modified_at_unix_ms != original.modified_at_unix_ms
            || now.identity != original.identity
        {
            return Err(DomainError::SourceChanged);
        }
        self.fence.check()
    }

    async fn read_checked(&mut self, offset: u64, len: usize) -> Result<Vec<u8>, DomainError> {
        self.check_stop()?;
        self.verify().await?;
        let bytes = self
            .assembly
            .source
            .read(&self.record.source, offset, len)
            .await?;
        self.verify().await?;
        self.check_stop()?;
        if bytes.len() != len {
            return Err(DomainError::SourceChanged);
        }
        Ok(bytes)
    }

    fn check_stop(&mut self) -> Result<(), DomainError> {
        self.fence.check()?;
        if self.stop.try_recv().is_ok() {
            return Err(DomainError::Cancelled);
        }
        Ok(())
    }
}

fn validate_receipt(receipt: UploadReceipt) -> Result<UploadReceipt, DomainError> {
    if !valid_key(&receipt.remote_entry_id.0)
        || sanitize_segment(&receipt.final_name).as_deref() != Some(receipt.final_name.as_str())
    {
        return Err(DomainError::OutcomeUnknown);
    }
    Ok(receipt)
}

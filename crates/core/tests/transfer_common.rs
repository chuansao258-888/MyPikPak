#![allow(dead_code)]

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, LogoutInput, PortResult,
        SessionService, StoredCredential,
    },
    transfers::{
        ControlAction, Destination, ENQUEUE_OPERATION, EnqueueOutcome, TransferEvent,
        TransferService, TransferSnapshot, TransferTaskView,
        ports::{
            CandidateState, Clock, CommitOutcome, DeleteOutcome, InsertOutcome, PreparedCommit,
            RevealOutcome, SegmentCheckpoint, SegmentedWriter, StagingWriter, StorageError,
            TransferFileSystem, TransferFuture, TransferRemote, TransferStore,
        },
    },
};
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    error::DomainError,
    session::{AccountScope, AttemptId},
    transfers::{
        ChunkFuture, ChunkSource, CommitIntent, DownloadSource, DownloadSourceKind,
        DownloadSourceToken, DownloadStream, FileIdentity, FinalFile, FolderPage, PrivatePath,
        RequestItem, StagingFile, StagingState, TransferId, TransferRequestRecord, TransferState,
        TransferTask,
    },
};
use tokio::sync::{mpsc, oneshot};

pub fn pattern(offset: u64, len: u64) -> Vec<u8> {
    (0..len)
        .map(|index| (((offset + index) * 31 + 7) % 256) as u8)
        .collect()
}

#[derive(Default)]
pub struct Identity {
    account: Mutex<String>,
}

impl Identity {
    fn credentials(&self) -> StoredCredential {
        let account = self.account.lock().unwrap().clone();
        StoredCredential {
            account_scope: account.clone(),
            account_label: account,
            access_token: "fake".into(),
            refresh_token: "fake".into(),
        }
    }
}

impl AuthRemote for Identity {
    fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        Box::pin(async {
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async {}),
            })
        })
    }
    fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credentials()) })
    }
    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn refresh_tokens<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credentials()) })
    }
    fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

impl CredentialStore for Identity {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        Box::pin(async { Ok(None) })
    }
    fn save<'a>(&'a self, _: &'a StoredCredential) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn clear(&self) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
        Box::pin(async { Ok(None) })
    }
    fn write_revocation<'a>(&'a self, _: &'a AccountScope) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn remove_revocation(&self) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

pub struct TestClock {
    now: AtomicU64,
    auto: bool,
    waiters: Mutex<Vec<(u64, oneshot::Sender<()>)>>,
}

impl TestClock {
    pub fn auto() -> Arc<Self> {
        Arc::new(Self {
            now: AtomicU64::new(1_700_000_000_000),
            auto: true,
            waiters: Mutex::default(),
        })
    }

    pub fn manual() -> Arc<Self> {
        Arc::new(Self {
            now: AtomicU64::new(1_700_000_000_000),
            auto: false,
            waiters: Mutex::default(),
        })
    }

    pub fn advance(&self, ms: u64) {
        self.advance_to(self.now_ms() + ms);
    }

    pub fn advance_to(&self, deadline_ms: u64) {
        self.now.fetch_max(deadline_ms, Relaxed);
        let mut waiters = self.waiters.lock().unwrap();
        let mut keep = Vec::new();
        for (deadline, sender) in waiters.drain(..) {
            if deadline <= deadline_ms {
                let _ = sender.send(());
            } else {
                keep.push((deadline, sender));
            }
        }
        *waiters = keep;
    }

    pub fn waiter_count(&self) -> usize {
        self.waiters.lock().unwrap().len()
    }
}

impl Clock for TestClock {
    fn now_ms(&self) -> u64 {
        self.now.load(Relaxed)
    }

    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> TransferFuture<'a, ()> {
        if self.auto || deadline_ms <= self.now_ms() {
            self.now.fetch_max(deadline_ms, Relaxed);
            return Box::pin(std::future::ready(Ok(())));
        }
        let (sender, receiver) = oneshot::channel();
        self.waiters.lock().unwrap().push((deadline_ms, sender));
        Box::pin(async move {
            let _ = receiver.await;
            Ok(())
        })
    }
}

#[derive(Default)]
struct MemInner {
    requests: HashMap<(String, String), TransferRequestRecord>,
    tasks: HashMap<TransferId, TransferTask>,
    segments: HashMap<TransferId, Vec<SegmentCheckpoint>>,
}

#[derive(Default)]
pub struct MemStore {
    inner: Mutex<MemInner>,
    pub fail_next: Mutex<Option<StorageError>>,
    pub calls: Mutex<Vec<&'static str>>,
}

impl MemStore {
    fn logged<T>(
        &self,
        name: &'static str,
        body: impl FnOnce(&mut MemInner) -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        self.calls.lock().unwrap().push(name);
        if let Some(error) = self.fail_next.lock().unwrap().take() {
            return Err(error);
        }
        body(&mut self.inner.lock().unwrap())
    }

    pub fn task(&self, id: &TransferId) -> Option<TransferTask> {
        self.inner.lock().unwrap().tasks.get(id).cloned()
    }

    pub fn put_task(&self, task: TransferTask) {
        self.inner
            .lock()
            .unwrap()
            .tasks
            .insert(task.transfer_id.clone(), task);
    }

    pub fn task_count(&self) -> usize {
        self.inner.lock().unwrap().tasks.len()
    }

    fn task_mut<'a>(
        inner: &'a mut MemInner,
        id: &TransferId,
    ) -> Result<&'a mut TransferTask, StorageError> {
        inner.tasks.get_mut(id).ok_or(StorageError::Failed)
    }
}

impl TransferStore for MemStore {
    fn find_request(
        &self,
        account: &str,
        request_id: &str,
    ) -> Result<Option<TransferRequestRecord>, StorageError> {
        self.logged("find_request", |inner| {
            Ok(inner
                .requests
                .get(&(account.to_string(), request_id.to_string()))
                .cloned())
        })
    }

    fn insert_request_and_tasks(
        &self,
        request: &TransferRequestRecord,
        tasks: &[TransferTask],
    ) -> Result<InsertOutcome, StorageError> {
        self.logged("insert_request_and_tasks", |inner| {
            let key = (request.account_scope.clone(), request.request_id.clone());
            if let Some(existing) = inner.requests.get(&key) {
                return Ok(if existing.request_digest == request.request_digest {
                    InsertOutcome::Replayed(existing.clone())
                } else {
                    InsertOutcome::Conflict
                });
            }
            let mut keys = HashSet::new();
            if request
                .items
                .iter()
                .any(|item| !keys.insert(item.item_key.clone()))
            {
                return Err(StorageError::Failed);
            }
            let mut ids = HashSet::new();
            for task in tasks {
                if !ids.insert(task.transfer_id.clone())
                    || inner.tasks.contains_key(&task.transfer_id)
                {
                    return Err(StorageError::Failed);
                }
            }
            for task in tasks {
                inner.tasks.insert(task.transfer_id.clone(), task.clone());
            }
            inner.requests.insert(key, request.clone());
            Ok(InsertOutcome::Inserted)
        })
    }

    fn load_account(&self, account: &str) -> Result<Vec<TransferTask>, StorageError> {
        self.logged("load_account", |inner| {
            let mut tasks: Vec<TransferTask> = inner
                .tasks
                .values()
                .filter(|task| task.account_scope == account)
                .cloned()
                .collect();
            tasks.sort_by(|a, b| {
                (a.created_at_ms, &a.transfer_id.0).cmp(&(b.created_at_ms, &b.transfer_id.0))
            });
            Ok(tasks)
        })
    }

    fn save_task_state(
        &self,
        id: &TransferId,
        state: TransferState,
        error_code: Option<&str>,
        transferred_bytes: Option<u64>,
    ) -> Result<(), StorageError> {
        self.logged("save_task_state", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.state = state;
            task.error_code = error_code.map(str::to_string);
            if let Some(bytes) = transferred_bytes {
                task.transferred_bytes = bytes;
            }
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn checkpoint_progress(
        &self,
        id: &TransferId,
        transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        self.logged("checkpoint_progress", |inner| {
            let task = Self::task_mut(inner, id)?;
            if task
                .total_bytes
                .is_some_and(|total| transferred_bytes > total)
            {
                return Err(StorageError::Failed);
            }
            task.transferred_bytes = transferred_bytes;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn record_staging(&self, id: &TransferId, staging: &StagingFile) -> Result<(), StorageError> {
        self.logged("record_staging", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.staging = Some(staging.clone());
            task.staging_state = StagingState::Owned;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn record_commit_intent(
        &self,
        id: &TransferId,
        intent: &CommitIntent,
    ) -> Result<(), StorageError> {
        self.logged("record_commit_intent", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.commit = Some(intent.clone());
            task.staging_state = StagingState::Committing;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn mark_completed(&self, id: &TransferId, final_file: &FinalFile) -> Result<(), StorageError> {
        self.logged("mark_completed", |inner| {
            inner.segments.remove(id);
            let task = Self::task_mut(inner, id)?;
            task.state = TransferState::Completed;
            task.final_file = Some(final_file.clone());
            task.error_code = None;
            task.updated_at_ms += 1;
            task.completed_at_ms = Some(task.updated_at_ms);
            Ok(())
        })
    }

    fn clear_staging(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("clear_staging", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.staging = None;
            task.staging_state = StagingState::Absent;
            task.commit = None;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn clear_commit(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("clear_commit", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.commit = None;
            task.staging_state = if task.staging.is_some() {
                StagingState::Owned
            } else {
                StagingState::None
            };
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn load_segments(&self, id: &TransferId) -> Result<Vec<SegmentCheckpoint>, StorageError> {
        self.logged("load_segments", |inner| {
            Ok(inner.segments.get(id).cloned().unwrap_or_default())
        })
    }

    fn save_segments(
        &self,
        id: &TransferId,
        segments: &[SegmentCheckpoint],
    ) -> Result<(), StorageError> {
        self.logged("save_segments", |inner| {
            inner.segments.insert(id.clone(), segments.to_vec());
            Ok(())
        })
    }

    fn checkpoint_segment(
        &self,
        id: &TransferId,
        segment_index: u32,
        downloaded_bytes: u64,
        total_transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        self.logged("checkpoint_segment", |inner| {
            if let Some(list) = inner.segments.get_mut(id)
                && let Some(seg) = list
                    .iter_mut()
                    .find(|seg| seg.segment_index == segment_index)
            {
                seg.downloaded_bytes = downloaded_bytes;
            }
            let task = Self::task_mut(inner, id)?;
            task.transferred_bytes = total_transferred_bytes;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn clear_segments(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("clear_segments", |inner| {
            inner.segments.remove(id);
            Ok(())
        })
    }

    fn reset_progress(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("reset_progress", |inner| {
            inner.segments.remove(id);
            let task = Self::task_mut(inner, id)?;
            task.transferred_bytes = 0;
            task.staging = None;
            task.staging_state = StagingState::None;
            task.commit = None;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn set_source_metadata(
        &self,
        id: &TransferId,
        identity: &str,
        bytes: u64,
    ) -> Result<(), StorageError> {
        self.logged("set_source_metadata", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.source_identity = identity.to_string();
            task.total_bytes = Some(bytes);
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn mark_removed(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("mark_removed", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.state = TransferState::Removed;
            task.staging = None;
            task.staging_state = StagingState::Absent;
            task.commit = None;
            task.removal_intent = false;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn set_removal_intent(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("set_removal_intent", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.removal_intent = true;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn clear_intent(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("clear_intent", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.removal_intent = false;
            task.updated_at_ms += 1;
            Ok(())
        })
    }
}

pub struct SourceSpec {
    pub kind: DownloadSourceKind,
    pub name: String,
    pub category: EntryCategory,
    pub total: u64,
    pub identity: String,
}

pub struct FakeRemote {
    pub clock: Arc<TestClock>,
    pub sources: Mutex<HashMap<String, SourceSpec>>,
    pub folders: Mutex<HashMap<String, Vec<DriveEntry>>>,
    pub resolve_log: Mutex<Vec<String>>,
    pub open_log: Mutex<Vec<(String, u64)>>,
    pub folder_log: Mutex<Vec<(String, Option<String>)>>,
    pub resolve_fail_once: Mutex<HashMap<String, DomainError>>,
    pub open_fail_once: Mutex<HashMap<String, DomainError>>,
    pub identity_override: Mutex<HashMap<String, String>>,
    pub expire_enabled: AtomicBool,
    pub expired_once: AtomicBool,
    pub wrong_start: AtomicBool,
    pub midstream_fail_after: Mutex<Option<u64>>,
    pub chunk_gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    pub gate_after_bytes: AtomicU64,
    pub duplicate_folder_cursor: AtomicBool,
    pub empty_folders: AtomicBool,
}

impl FakeRemote {
    pub fn new(clock: Arc<TestClock>) -> Self {
        Self {
            clock,
            sources: Mutex::default(),
            folders: Mutex::default(),
            resolve_log: Mutex::default(),
            open_log: Mutex::default(),
            folder_log: Mutex::default(),
            resolve_fail_once: Mutex::default(),
            open_fail_once: Mutex::default(),
            identity_override: Mutex::default(),
            expire_enabled: AtomicBool::new(false),
            expired_once: AtomicBool::new(false),
            wrong_start: AtomicBool::new(false),
            midstream_fail_after: Mutex::new(None),
            chunk_gate: Mutex::new(None),
            gate_after_bytes: AtomicU64::new(0),
            duplicate_folder_cursor: AtomicBool::new(false),
            empty_folders: AtomicBool::new(false),
        }
    }

    pub fn add_file(&self, id: &str, name: &str, category: EntryCategory, total: u64) {
        self.sources.lock().unwrap().insert(
            id.into(),
            SourceSpec {
                kind: DownloadSourceKind::File,
                name: name.into(),
                category,
                total,
                identity: format!("identity:{id}"),
            },
        );
    }

    pub fn add_folder(&self, id: &str, name: &str, children: Vec<DriveEntry>) {
        self.sources.lock().unwrap().insert(
            id.into(),
            SourceSpec {
                kind: DownloadSourceKind::Folder,
                name: name.into(),
                category: EntryCategory::Folder,
                total: 0,
                identity: format!("folder:{id}"),
            },
        );
        self.folders.lock().unwrap().insert(id.into(), children);
    }

    pub fn resolve_count(&self) -> usize {
        self.resolve_log.lock().unwrap().len()
    }

    pub fn open_count(&self) -> usize {
        self.open_log.lock().unwrap().len()
    }

    pub fn gate_first_chunk(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        *self.chunk_gate.lock().unwrap() = Some((entered_tx, release_rx));
        (entered_rx, release_tx)
    }
}

pub fn file_entry(id: &str, name: &str, category: EntryCategory) -> DriveEntry {
    DriveEntry {
        id: EntryId(id.into()),
        name: name.into(),
        kind: EntryKind::File,
        category,
        size_bytes: None,
        modified_at: None,
        starred: false,
    }
}

pub fn folder_entry(id: &str, name: &str) -> DriveEntry {
    DriveEntry {
        id: EntryId(id.into()),
        name: name.into(),
        kind: EntryKind::Folder,
        category: EntryCategory::Folder,
        size_bytes: None,
        modified_at: None,
        starred: false,
    }
}

impl TransferRemote for FakeRemote {
    fn resolve_source<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> TransferFuture<'a, DownloadSource> {
        Box::pin(async move {
            self.resolve_log.lock().unwrap().push(id.0.clone());
            if let Some(error) = self.resolve_fail_once.lock().unwrap().remove(&id.0) {
                return Err(error);
            }
            let sources = self.sources.lock().unwrap();
            let spec = sources.get(&id.0).ok_or(DomainError::DriveNotFound)?;
            let identity = self
                .identity_override
                .lock()
                .unwrap()
                .get(&id.0)
                .cloned()
                .unwrap_or_else(|| spec.identity.clone());
            let folder = spec.kind == DownloadSourceKind::Folder;
            let _ = account;
            Ok(DownloadSource {
                kind: spec.kind,
                name: spec.name.clone(),
                category: spec.category,
                token: (!folder).then(|| DownloadSourceToken(format!("token:{}", id.0))),
                size_bytes: (!folder).then_some(spec.total),
                identity,
                expires_at_ms: self.clock.now_ms() + 60_000,
            })
        })
    }

    fn open_stream<'a>(
        &'a self,
        account: &'a AccountScope,
        token: &'a DownloadSourceToken,
        offset: u64,
        max_len: u64,
    ) -> TransferFuture<'a, DownloadStream> {
        Box::pin(async move {
            let id = token
                .0
                .strip_prefix("token:")
                .ok_or(DomainError::DriveNotFound)?
                .to_string();
            self.open_log.lock().unwrap().push((id.clone(), offset));
            let _ = account;
            if self.expire_enabled.load(Relaxed) && !self.expired_once.swap(true, Relaxed) {
                return Err(DomainError::TransferSourceExpired);
            }
            if let Some(error) = self.open_fail_once.lock().unwrap().remove(&id) {
                return Err(error);
            }
            let sources = self.sources.lock().unwrap();
            let spec = sources.get(&id).ok_or(DomainError::DriveNotFound)?;
            if offset > spec.total {
                return Err(DomainError::InvalidInput);
            }
            let start = if self.wrong_start.load(Relaxed) {
                offset + 1
            } else {
                offset
            };
            let identity = self
                .identity_override
                .lock()
                .unwrap()
                .get(&id)
                .cloned()
                .unwrap_or_else(|| spec.identity.clone());
            Ok(DownloadStream {
                start,
                end: (offset + max_len).min(spec.total),
                total: spec.total,
                identity,
                chunks: Box::new(MemChunks {
                    position: offset,
                    total: spec.total,
                    fail_after: self.midstream_fail_after.lock().unwrap().take(),
                    gate: self.chunk_gate.lock().unwrap().take(),
                    gate_after: self.gate_after_bytes.load(Relaxed),
                }),
            })
        })
    }

    fn list_folder_children<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
        cursor: Option<&'a str>,
    ) -> TransferFuture<'a, FolderPage> {
        Box::pin(async move {
            self.folder_log
                .lock()
                .unwrap()
                .push((id.0.clone(), cursor.map(str::to_string)));
            let _ = account;
            if self.empty_folders.load(Relaxed) {
                return Ok(FolderPage {
                    items: Vec::new(),
                    next_cursor: None,
                });
            }
            let folders = self.folders.lock().unwrap();
            let children = folders.get(&id.0).ok_or(DomainError::DriveNotFound)?;
            let offset = cursor
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| DomainError::DriveInvalidResponse)
                })
                .transpose()?
                .unwrap_or(0);
            let end = offset + 2;
            let next_cursor = if end < children.len() {
                Some(end.to_string())
            } else if self.duplicate_folder_cursor.load(Relaxed) && offset > 0 {
                Some(offset.to_string())
            } else {
                None
            };
            Ok(FolderPage {
                items: children.iter().skip(offset).take(2).cloned().collect(),
                next_cursor,
            })
        })
    }
}

struct MemChunks {
    position: u64,
    total: u64,
    fail_after: Option<u64>,
    gate: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    gate_after: u64,
}

impl ChunkSource for MemChunks {
    fn next_chunk<'a>(&'a mut self, max_len: u64) -> ChunkFuture<'a> {
        Box::pin(async move {
            if self.position >= self.gate_after
                && let Some((entered, release)) = self.gate.take()
            {
                let _ = entered.send(());
                if release.await.is_err() {
                    return Err(DomainError::Cancelled);
                }
            }
            if self.position >= self.total {
                return Ok(None);
            }
            if self
                .fail_after
                .is_some_and(|threshold| self.position >= threshold)
            {
                return Err(DomainError::NetworkFailed);
            }
            let len = max_len.min(self.total - self.position);
            let bytes = pattern(self.position, len);
            self.position += len;
            Ok(Some(bytes))
        })
    }
}

pub struct FsEntry {
    pub owner: Option<String>,
    pub bytes: u64,
    pub identity: Option<FileIdentity>,
}

struct PreparedEntry {
    owner: String,
    destination: String,
    bytes: u64,
    identity: Option<FileIdentity>,
}

#[derive(Default)]
struct FsInner {
    staging: HashMap<String, FsEntry>,
    files: HashMap<String, FsEntry>,
    prepared: HashMap<String, PreparedEntry>,
    dirs: HashSet<String>,
    delete_completed_log: Vec<String>,
    reveal_log: Vec<String>,
    finalize_log: Vec<String>,
    finalize_gate: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    fail_method: Option<(&'static str, DomainError)>,
    cross_volume: bool,
    identity_unavailable: bool,
}

#[derive(Clone, Default)]
pub struct FakeFs {
    inner: Arc<Mutex<FsInner>>,
}

pub fn join_path(destination: &PrivatePath, relative_dir: &str, name: &str) -> String {
    if relative_dir.is_empty() {
        format!("{}/{name}", destination.0)
    } else {
        format!("{}/{relative_dir}/{name}", destination.0)
    }
}

impl FakeFs {
    pub fn gate_finalize(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered, enter) = oneshot::channel();
        let (release, released) = oneshot::channel();
        self.inner.lock().unwrap().finalize_gate = Some((entered, released));
        (enter, release)
    }
    pub fn set_cross_volume(&self, cross_volume: bool) {
        self.inner.lock().unwrap().cross_volume = cross_volume;
    }

    pub fn set_identity_unavailable(&self, unavailable: bool) {
        self.inner.lock().unwrap().identity_unavailable = unavailable;
    }

    pub fn fail_next(&self, method: &'static str, error: DomainError) {
        self.inner.lock().unwrap().fail_method = Some((method, error));
    }

    pub fn put_staging(&self, path: &str, owner: &str, bytes: u64, identity: Option<FileIdentity>) {
        self.inner.lock().unwrap().staging.insert(
            path.into(),
            FsEntry {
                owner: Some(owner.into()),
                bytes,
                identity,
            },
        );
    }

    pub fn put_final(&self, path: &str, bytes: u64, identity: Option<FileIdentity>) {
        self.inner.lock().unwrap().files.insert(
            path.into(),
            FsEntry {
                owner: None,
                bytes,
                identity,
            },
        );
    }

    pub fn put_prepared(
        &self,
        path: &str,
        owner: &str,
        destination: &str,
        bytes: u64,
        identity: Option<FileIdentity>,
    ) {
        self.inner.lock().unwrap().prepared.insert(
            path.into(),
            PreparedEntry {
                owner: owner.into(),
                destination: destination.into(),
                bytes,
                identity,
            },
        );
    }

    pub fn staging_bytes(&self, path: &str) -> Option<u64> {
        self.inner
            .lock()
            .unwrap()
            .staging
            .get(path)
            .map(|entry| entry.bytes)
    }

    pub fn remove_staging(&self, path: &str) {
        self.inner.lock().unwrap().staging.remove(path);
    }

    pub fn final_entry(&self, path: &str) -> Option<(u64, Option<FileIdentity>)> {
        self.inner
            .lock()
            .unwrap()
            .files
            .get(path)
            .map(|entry| (entry.bytes, entry.identity.clone()))
    }

    pub fn prepared_count(&self) -> usize {
        self.inner.lock().unwrap().prepared.len()
    }

    pub fn file_count(&self) -> usize {
        self.inner.lock().unwrap().files.len()
    }

    pub fn staging_count(&self) -> usize {
        self.inner.lock().unwrap().staging.len()
    }

    pub fn delete_completed_log(&self) -> Vec<String> {
        self.inner.lock().unwrap().delete_completed_log.clone()
    }

    pub fn finalize_log(&self) -> Vec<String> {
        self.inner.lock().unwrap().finalize_log.clone()
    }

    fn check_fail(inner: &mut FsInner, method: &'static str) -> Result<(), DomainError> {
        if inner.fail_method.is_some_and(|(name, _)| name == method) {
            let (_, error) = inner.fail_method.take().unwrap();
            return Err(error);
        }
        Ok(())
    }

    fn size_of(inner: &FsInner, path: &str) -> Option<u64> {
        inner
            .staging
            .get(path)
            .map(|entry| entry.bytes)
            .or_else(|| inner.files.get(path).map(|entry| entry.bytes))
    }

    fn identity_of(inner: &FsInner, path: &str) -> Option<FileIdentity> {
        inner
            .staging
            .get(path)
            .and_then(|entry| entry.identity.clone())
            .or_else(|| {
                inner
                    .files
                    .get(path)
                    .and_then(|entry| entry.identity.clone())
            })
    }
}

impl TransferFileSystem for FakeFs {
    fn create_staging<'a>(
        &'a self,
        id: &'a TransferId,
        owner: &'a str,
    ) -> TransferFuture<'a, StagingFile> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "create_staging")?;
            let path = format!("staging://{}/{owner}", id.0);
            inner.staging.insert(
                path.clone(),
                FsEntry {
                    owner: Some(owner.into()),
                    bytes: 0,
                    identity: None,
                },
            );
            Ok(StagingFile {
                path: PrivatePath(path),
                owner: owner.into(),
                identity: None,
            })
        })
    }

    fn staging_size<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, Option<u64>> {
        Box::pin(async move {
            let inner = self.inner.lock().unwrap();
            Ok(Self::size_of(&inner, &path.0))
        })
    }

    fn file_identity<'a>(
        &'a self,
        path: &'a PrivatePath,
    ) -> TransferFuture<'a, Option<FileIdentity>> {
        Box::pin(async move {
            let inner = self.inner.lock().unwrap();
            Ok(Self::identity_of(&inner, &path.0))
        })
    }

    fn open_append<'a>(
        &'a self,
        path: &'a PrivatePath,
        offset: u64,
    ) -> TransferFuture<'a, Box<dyn StagingWriter>> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "open_append")?;
            let entry = inner.staging.get(&path.0).ok_or(DomainError::FileFailed)?;
            if entry.bytes < offset {
                return Err(DomainError::FileFailed);
            }
            Ok(Box::new(MemWriter {
                fs: self.clone(),
                path: path.0.clone(),
                position: offset,
            }) as Box<dyn StagingWriter>)
        })
    }

    fn open_segmented<'a>(
        &'a self,
        path: &'a PrivatePath,
        total_size: u64,
    ) -> TransferFuture<'a, Arc<dyn SegmentedWriter>> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "open_segmented")?;
            let entry = inner
                .staging
                .get_mut(&path.0)
                .ok_or(DomainError::FileFailed)?;
            entry.bytes = total_size;
            Ok(Arc::new(MemSegmentedWriter {
                fs: self.clone(),
                path: path.0.clone(),
                total_size,
            }) as Arc<dyn SegmentedWriter>)
        })
    }

    fn prepare_commit<'a>(
        &'a self,
        staging: &'a StagingFile,
        destination: &'a PrivatePath,
        _relative_dir: &'a str,
        owner: &'a str,
    ) -> TransferFuture<'a, PreparedCommit> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "prepare_commit")?;
            let entry = inner
                .staging
                .get(&staging.path.0)
                .ok_or(DomainError::FileFailed)?;
            let bytes = entry.bytes;
            let identity = entry.identity.clone();
            if inner.cross_volume {
                let path = format!("prepared://{owner}");
                inner.prepared.insert(
                    path.clone(),
                    PreparedEntry {
                        owner: owner.into(),
                        destination: destination.0.clone(),
                        bytes,
                        identity: identity.clone(),
                    },
                );
                Ok(PreparedCommit {
                    source_path: PrivatePath(path),
                    source_identity: identity,
                    cross_volume: true,
                })
            } else {
                Ok(PreparedCommit {
                    source_path: staging.path.clone(),
                    source_identity: identity,
                    cross_volume: false,
                })
            }
        })
    }

    fn finalize_commit<'a>(
        &'a self,
        prepared: &'a PreparedCommit,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
        candidate: &'a str,
    ) -> TransferFuture<'a, CommitOutcome> {
        Box::pin(async move {
            let gate = self.inner.lock().unwrap().finalize_gate.take();
            if let Some((entered, released)) = gate {
                let _ = entered.send(());
                released.await.map_err(|_| DomainError::Cancelled)?;
            }
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "finalize_commit")?;
            let target = join_path(destination, relative_dir, candidate);
            inner.finalize_log.push(target.clone());
            if inner.files.contains_key(&target) {
                return Ok(CommitOutcome::NameTaken);
            }
            let (bytes, identity) = if prepared.cross_volume {
                let entry = inner
                    .prepared
                    .remove(&prepared.source_path.0)
                    .ok_or(DomainError::FileFailed)?;
                (entry.bytes, entry.identity)
            } else {
                let entry = inner
                    .staging
                    .remove(&prepared.source_path.0)
                    .ok_or(DomainError::FileFailed)?;
                (entry.bytes, entry.identity)
            };
            inner.files.insert(
                target.clone(),
                FsEntry {
                    owner: None,
                    bytes,
                    identity: identity.clone(),
                },
            );
            Ok(CommitOutcome::Committed(FinalFile {
                path: PrivatePath(target),
                identity,
            }))
        })
    }

    fn discard_prepared<'a>(&'a self, prepared: &'a PreparedCommit) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            if prepared.cross_volume {
                self.inner
                    .lock()
                    .unwrap()
                    .prepared
                    .remove(&prepared.source_path.0);
            }
            Ok(())
        })
    }

    fn discard_orphan_prepared<'a>(
        &'a self,
        destination: &'a PrivatePath,
        _id: &'a TransferId,
        owner: &'a str,
    ) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .unwrap()
                .prepared
                .retain(|_, entry| !(entry.owner == owner && entry.destination == destination.0));
            Ok(())
        })
    }

    fn delete_owned_staging<'a>(&'a self, staging: &'a StagingFile) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            if inner
                .staging
                .get(&staging.path.0)
                .is_some_and(|entry| entry.owner.as_deref() == Some(staging.owner.as_str()))
            {
                inner.staging.remove(&staging.path.0);
            }
            Ok(())
        })
    }

    fn delete_completed<'a>(&'a self, file: &'a FinalFile) -> TransferFuture<'a, DeleteOutcome> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "delete_completed")?;
            inner.delete_completed_log.push(file.path.0.clone());
            let Some(entry) = inner.files.get(&file.path.0) else {
                return Ok(DeleteOutcome::Missing);
            };
            if file.identity.is_some() && file.identity != entry.identity {
                return Ok(DeleteOutcome::IdentityMismatch);
            }
            inner.files.remove(&file.path.0);
            Ok(DeleteOutcome::Deleted)
        })
    }

    fn create_directory<'a>(
        &'a self,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
    ) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "create_directory")?;
            if !relative_dir.is_empty() {
                inner
                    .dirs
                    .insert(format!("{}/{relative_dir}", destination.0));
            }
            Ok(())
        })
    }

    fn inspect_candidate<'a>(
        &'a self,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
        candidate: &'a str,
    ) -> TransferFuture<'a, CandidateState> {
        Box::pin(async move {
            let inner = self.inner.lock().unwrap();
            let target = join_path(destination, relative_dir, candidate);
            Ok(match inner.files.get(&target) {
                Some(entry) => CandidateState::Present {
                    path: PrivatePath(target),
                    identity: entry.identity.clone(),
                },
                None => CandidateState::Missing,
            })
        })
    }

    fn reveal<'a>(&'a self, file: &'a FinalFile) -> TransferFuture<'a, RevealOutcome> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "reveal")?;
            inner.reveal_log.push(file.path.0.clone());
            Ok(match inner.files.get(&file.path.0) {
                Some(entry) if file.identity.is_none() || entry.identity == file.identity => {
                    RevealOutcome::Revealed
                }
                _ => RevealOutcome::MissingOrReplaced,
            })
        })
    }
}

struct MemSegmentedWriter {
    fs: FakeFs,
    path: String,
    total_size: u64,
}

impl SegmentedWriter for MemSegmentedWriter {
    fn write_at<'a>(&'a self, offset: u64, bytes: &'a [u8]) -> TransferFuture<'a, ()> {
        let len = bytes.len() as u64;
        Box::pin(async move {
            let mut inner = self.fs.inner.lock().unwrap();
            let entry = inner
                .staging
                .get_mut(&self.path)
                .ok_or(DomainError::FileFailed)?;
            if offset + len > self.total_size {
                return Err(DomainError::FileFailed);
            }
            entry.bytes = entry.bytes.max(self.total_size);
            Ok(())
        })
    }

    fn sync_data<'a>(&'a self) -> TransferFuture<'a, Option<FileIdentity>> {
        Box::pin(async move {
            let mut inner = self.fs.inner.lock().unwrap();
            if inner.identity_unavailable {
                return Ok(None);
            }
            let entry = inner
                .staging
                .get_mut(&self.path)
                .ok_or(DomainError::FileFailed)?;
            let identity = FileIdentity {
                volume_serial: "vol-synthetic".into(),
                file_index: format!("index:{}:{}", self.path, entry.bytes),
            };
            entry.identity = Some(identity.clone());
            Ok(Some(identity))
        })
    }

    fn close(self: Arc<Self>) -> TransferFuture<'static, ()> {
        Box::pin(async move { Ok(()) })
    }
}

struct MemWriter {
    fs: FakeFs,
    path: String,
    position: u64,
}

impl StagingWriter for MemWriter {
    fn append<'a>(&'a mut self, bytes: &'a [u8]) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            let mut inner = self.fs.inner.lock().unwrap();
            let entry = inner
                .staging
                .get_mut(&self.path)
                .ok_or(DomainError::FileFailed)?;
            if entry.bytes != self.position {
                return Err(DomainError::FileFailed);
            }
            entry.bytes += bytes.len() as u64;
            self.position = entry.bytes;
            Ok(())
        })
    }

    fn sync_data<'a>(&'a mut self) -> TransferFuture<'a, Option<FileIdentity>> {
        Box::pin(async move {
            let mut inner = self.fs.inner.lock().unwrap();
            if inner.identity_unavailable {
                return Ok(None);
            }
            let entry = inner
                .staging
                .get_mut(&self.path)
                .ok_or(DomainError::FileFailed)?;
            let identity = FileIdentity {
                volume_serial: "vol-synthetic".into(),
                file_index: format!("index:{}:{}", self.path, entry.bytes),
            };
            entry.identity = Some(identity.clone());
            Ok(Some(identity))
        })
    }

    fn close(self: Box<Self>) -> TransferFuture<'static, ()> {
        Box::pin(async { Ok(()) })
    }
}

pub(crate) struct Fixture {
    pub identity: Arc<Identity>,
    pub session: Arc<SessionService>,
    pub capability: Arc<CapabilityService>,
    pub clock: Arc<TestClock>,
    pub remote: Arc<FakeRemote>,
    pub store: Arc<MemStore>,
    pub fs: FakeFs,
    pub service: Arc<TransferService>,
}

impl Fixture {
    pub fn new() -> Self {
        Self::build(true, true, TestClock::auto(), 0)
    }

    pub fn build(
        transfer_enabled: bool,
        store_enabled: bool,
        clock: Arc<TestClock>,
        rate_bytes_per_sec: u64,
    ) -> Self {
        let mut wired = vec![(LOGIN_OPERATION, AdapterKind::Fake)];
        if transfer_enabled {
            wired.push((ENQUEUE_OPERATION, AdapterKind::Fake));
        }
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../specs/providers/pikpak/catalog.json"),
                &wired,
            )
            .unwrap(),
        );
        let identity = Arc::new(Identity::default());
        let session = Arc::new(SessionService::new(
            "transfer-test".into(),
            capability.clone(),
            Some(identity.clone()),
            identity.clone(),
        ));
        let remote = Arc::new(FakeRemote::new(clock.clone()));
        let store = Arc::new(MemStore::default());
        let fs = FakeFs::default();
        let service = TransferService::new(
            capability.clone(),
            session.clone(),
            Some(remote.clone()),
            store_enabled.then(|| store.clone() as Arc<dyn TransferStore>),
            Arc::new(fs.clone()),
            clock.clone(),
            rate_bytes_per_sec,
        );
        Self {
            identity,
            session,
            capability,
            clock,
            remote,
            store,
            fs,
            service,
        }
    }

    pub async fn login(&self, account: &str) -> String {
        *self.identity.account.lock().unwrap() = account.into();
        let login = self.session.start_login().await.unwrap();
        self.session.run_login(&login.attempt_id).await;
        self.session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id
    }

    pub async fn logout(&self, id: &str) {
        self.session
            .logout(LogoutInput {
                expected_session_id: Some(id.into()),
                ..Default::default()
            })
            .await
            .unwrap();
    }

    pub fn destination(&self) -> Destination {
        Destination {
            label: "下载".into(),
            path: PrivatePath("synthetic-destination".into()),
            key: "grant-synthetic".into(),
        }
    }

    pub async fn enqueue(
        &self,
        session_id: &str,
        request_id: &str,
        entries: &[&str],
    ) -> Result<EnqueueOutcome, DomainError> {
        self.service
            .enqueue_download(
                session_id,
                request_id,
                entries.iter().map(|id| EntryId((*id).into())).collect(),
                self.destination(),
            )
            .await
    }

    pub async fn wait_for(
        &self,
        session_id: &str,
        predicate: impl Fn(&TransferSnapshot) -> bool,
    ) -> TransferSnapshot {
        let mut last_error = None;
        for _ in 0..50_000 {
            match self.service.snapshot(session_id).await {
                Ok(snapshot) => {
                    if predicate(&snapshot) {
                        return snapshot;
                    }
                }
                Err(error) => last_error = Some(error),
            }
            tokio::task::yield_now().await;
        }
        panic!("condition not reached; last error: {last_error:?}");
    }

    pub async fn wait_state(
        &self,
        session_id: &str,
        id: &TransferId,
        state: TransferState,
    ) -> TransferSnapshot {
        self.wait_for(session_id, |snapshot| {
            snapshot
                .tasks
                .iter()
                .any(|task| task.transfer_id == *id && task.state == state)
        })
        .await
    }

    pub async fn control(
        &self,
        session_id: &str,
        action: ControlAction,
        ids: &[TransferId],
    ) -> Result<mypikpak_core::transfers::ControlOutcome, DomainError> {
        self.service.control(session_id, action, ids.to_vec()).await
    }
}

pub fn view_of<'a>(snapshot: &'a TransferSnapshot, id: &TransferId) -> &'a TransferTaskView {
    snapshot
        .tasks
        .iter()
        .find(|task| task.transfer_id == *id)
        .expect("task present in snapshot")
}

pub fn drain_events(receiver: &mut mpsc::Receiver<TransferEvent>) -> Vec<TransferEvent> {
    let mut events = Vec::new();
    while let Ok(event) = receiver.try_recv() {
        events.push(event);
    }
    events
}

pub fn sample_task(id: &str, account: &str, total: u64) -> TransferTask {
    TransferTask {
        transfer_id: TransferId(id.into()),
        account_scope: account.into(),
        request_id: "req-sample".into(),
        source_entry_id: EntryId(format!("entry-{id}")),
        source_identity: format!("identity:entry-{id}"),
        display_name: format!("{id}.bin"),
        category: EntryCategory::Other,
        relative_dir: String::new(),
        total_bytes: Some(total),
        transferred_bytes: 0,
        state: TransferState::Queued,
        staging_state: StagingState::None,
        staging: None,
        destination_path: PrivatePath("synthetic-destination".into()),
        destination_label: "下载".into(),
        commit: None,
        final_file: None,
        removal_intent: false,
        error_code: None,
        created_at_ms: 1_700_000_000_000,
        updated_at_ms: 1_700_000_000_000,
        completed_at_ms: None,
    }
}

pub fn sample_identity(index: &str) -> FileIdentity {
    FileIdentity {
        volume_serial: "vol-synthetic".into(),
        file_index: format!("index:{index}"),
    }
}

pub fn accepted_item(entry: &str, transfer: &str) -> RequestItem {
    RequestItem {
        item_key: format!("{entry}\u{1f}"),
        source_entry_id: EntryId(entry.into()),
        outcome: mypikpak_domain::transfers::RequestItemOutcome::Accepted,
        transfer_id: Some(TransferId(transfer.into())),
        error_code: None,
    }
}

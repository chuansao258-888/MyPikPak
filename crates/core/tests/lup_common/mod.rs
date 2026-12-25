#![allow(dead_code)]
//! LUP L1 integration fixture: a folder-job source, a counting upload peer
//! and a small drive remote, over the shared in-memory upload store.

#[path = "../upload_common/mod.rs"]
mod upload_common;

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{DriveRemote, DriveService},
    session::LOGIN_OPERATION,
    transfers::{
        ENQUEUE_OPERATION, TransferService, UPLOAD_ENQUEUE_OPERATION, UPLOAD_RESULT_OPERATION,
        UploadAssembly, UploadCompletionSlot, UploadInput,
        ports::{
            FolderCount, FolderDirEntry, FolderJobSource, FolderPortion, FolderPortionFile,
            ResolvedUpload, SourceGrants, TransferFuture, UploadPart, UploadPlan, UploadRemote,
            UploadRemoteRef, UploadResult, UploadTargetChild, UploadWrite,
        },
    },
};
use mypikpak_domain::{
    drive::{
        DriveEntry, DriveEntryDetail, DriveListQuery, DrivePage, EntryCategory, EntryId, EntryKind,
        FolderCreateOutcome,
    },
    error::DomainError,
    session::AccountScope,
    transfers::{
        OperationId, PrivatePath, SourceFingerprint, SourceGrantId, UploadCandidate,
        UploadCandidateKind, UploadReceipt,
    },
};

pub use upload_common::{TestClock, UploadStore};

#[derive(Clone)]
pub struct JobFile {
    pub rel_dir: String,
    pub name: String,
    pub size: u64,
}

impl JobFile {
    fn cursor_path(&self) -> String {
        if self.rel_dir.is_empty() {
            self.name.clone()
        } else {
            format!("{}/{}", self.rel_dir, self.name)
        }
    }
}

pub struct JobFolder {
    pub root: String,
    pub name: String,
    pub files: Vec<JobFile>,
    pub count_done: bool,
}

#[derive(Default)]
pub struct JobSource {
    pub folders: Mutex<HashMap<String, JobFolder>>,
    /// F23: the next portion walk panics once inside the spawned task.
    pub panic_portion_once: std::sync::atomic::AtomicBool,
    /// F17: the next portion walk fails with this error.
    pub portion_error: Mutex<Option<DomainError>>,
}

impl JobSource {
    pub fn add_folder(&self, grant: &str, name: &str, files: Vec<JobFile>) {
        self.folders.lock().unwrap().insert(
            grant.to_string(),
            JobFolder {
                root: format!("private/{grant}"),
                name: name.to_string(),
                files,
                count_done: true,
            },
        );
    }

    /// F13: the platform count of this grant is still running.
    pub fn set_count_done(&self, grant: &str, done: bool) {
        if let Some(folder) = self.folders.lock().unwrap().get_mut(grant) {
            folder.count_done = done;
        }
    }

    fn folder_by_root(&self, root: &str) -> Option<JobFolder> {
        self.folders
            .lock()
            .unwrap()
            .values()
            .find(|folder| folder.root == root)
            .cloned()
    }
}

impl Clone for JobFolder {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            name: self.name.clone(),
            files: self.files.clone(),
            count_done: self.count_done,
        }
    }
}

fn synthetic_fingerprint(size: u64) -> SourceFingerprint {
    SourceFingerprint {
        size_bytes: size,
        modified_at_unix_ms: 1,
        identity: Some("identity".into()),
        content_hash: None,
    }
}

impl SourceGrants for JobSource {
    fn resolve(
        &self,
        _: &str,
        grant: &SourceGrantId,
    ) -> Result<(UploadCandidate, Vec<ResolvedUpload>, u32), DomainError> {
        Ok((
            UploadCandidate {
                source_grant_id: grant.clone(),
                kind: UploadCandidateKind::File,
                display_name: "loose.bin".into(),
                relative_dir: String::new(),
                file_count: 1,
                total_bytes: 6,
            },
            vec![ResolvedUpload {
                path: PrivatePath(format!("private/{}", grant.0)),
                fingerprint: synthetic_fingerprint(6),
                name: "loose.bin".into(),
                relative_dir: String::new(),
            }],
            0,
        ))
    }

    fn folder_job_source(
        &self,
        _: &str,
        grant: &SourceGrantId,
    ) -> Result<Option<FolderJobSource>, DomainError> {
        // F3: an unknown/expired grant is an error for that grant only.
        if grant.0.starts_with("denied") {
            return Err(DomainError::SourceUnreadable);
        }
        Ok(self
            .folders
            .lock()
            .unwrap()
            .get(&grant.0)
            .map(|folder| FolderJobSource {
                root: PrivatePath(folder.root.clone()),
                name: folder.name.clone(),
            }))
    }

    fn folder_scan_progress(&self, _: &str, grant: &SourceGrantId) -> Option<(u64, u64, bool)> {
        let folders = self.folders.lock().unwrap();
        let folder = folders.get(&grant.0)?;
        Some((
            folder.files.len() as u64,
            folder.files.iter().map(|file| file.size).sum(),
            folder.count_done,
        ))
    }

    fn count_folder<'a>(&'a self, root: &'a PrivatePath) -> TransferFuture<'a, FolderCount> {
        let folder = self.folder_by_root(&root.0);
        Box::pin(async move {
            let folder = folder.ok_or(DomainError::SourceUnreadable)?;
            Ok(FolderCount {
                files: folder.files.len() as u64,
                bytes: folder.files.iter().map(|file| file.size).sum(),
                empty_dirs: 0,
            })
        })
    }

    fn folder_portion<'a>(
        &'a self,
        root: &'a PrivatePath,
        cursor: Option<&'a str>,
        limit: usize,
    ) -> TransferFuture<'a, FolderPortion> {
        let folder = self.folder_by_root(&root.0);
        let cursor = cursor.map(str::to_string);
        let panic_once = self
            .panic_portion_once
            .swap(false, std::sync::atomic::Ordering::Relaxed);
        let error = self.portion_error.lock().unwrap().take();
        Box::pin(async move {
            if panic_once {
                panic!("synthetic portion panic");
            }
            if let Some(error) = error {
                return Err(error);
            }
            let folder = folder.ok_or(DomainError::SourceUnreadable)?;
            let mut files: Vec<&JobFile> = folder.files.iter().collect();
            files.sort_by(|a, b| a.cursor_path().cmp(&b.cursor_path()));
            let mut out = Vec::new();
            let mut exhausted = true;
            for (ordinal, file) in files.iter().enumerate() {
                if cursor
                    .as_deref()
                    .is_some_and(|cursor| file.cursor_path().as_str() <= cursor)
                {
                    continue;
                }
                if out.len() >= limit {
                    exhausted = false;
                    break;
                }
                out.push(FolderPortionFile {
                    path: PrivatePath(format!("{}/{}", folder.root, file.cursor_path())),
                    name: file.name.clone(),
                    relative_dir: file.rel_dir.clone(),
                    ordinal: ordinal as u64,
                    fingerprint: synthetic_fingerprint(file.size),
                });
            }
            Ok(FolderPortion {
                files: out,
                exhausted,
            })
        })
    }

    fn folder_dirs<'a>(&'a self, root: &'a PrivatePath) -> TransferFuture<'a, Vec<String>> {
        let folder = self.folder_by_root(&root.0);
        Box::pin(async move {
            let folder = folder.ok_or(DomainError::SourceUnreadable)?;
            let mut dirs: Vec<String> = vec![String::new()];
            for file in &folder.files {
                if !file.rel_dir.is_empty() && !dirs.contains(&file.rel_dir) {
                    dirs.push(file.rel_dir.clone());
                }
            }
            Ok(dirs)
        })
    }

    fn folder_dir_entries<'a>(
        &'a self,
        root: &'a PrivatePath,
        dir: &'a str,
    ) -> TransferFuture<'a, Vec<FolderDirEntry>> {
        let folder = self.folder_by_root(&root.0);
        Box::pin(async move {
            let folder = folder.ok_or(DomainError::SourceUnreadable)?;
            let mut entries: Vec<_> = folder
                .files
                .iter()
                .filter(|file| file.rel_dir == dir)
                .map(|file| FolderDirEntry {
                    name: file.name.clone(),
                    size: file.size,
                    path: PrivatePath(format!("{}/{}", folder.root, file.cursor_path())),
                })
                .collect();
            entries.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(entries)
        })
    }

    fn consume(&self, _: &str, _: &[SourceGrantId]) {}

    fn fingerprint<'a>(&'a self, _: &'a PrivatePath) -> TransferFuture<'a, SourceFingerprint> {
        Box::pin(async { Ok(synthetic_fingerprint(6)) })
    }

    fn hash<'a>(&'a self, _: &'a PrivatePath) -> TransferFuture<'a, String> {
        Box::pin(async { Ok("synthetic-hash".into()) })
    }

    fn read<'a>(
        &'a self,
        _: &'a PrivatePath,
        offset: u64,
        len: usize,
    ) -> TransferFuture<'a, Vec<u8>> {
        Box::pin(async move {
            Ok((offset..offset + len as u64)
                .map(|byte| byte as u8)
                .collect())
        })
    }
}

type PutGate = (
    usize,
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

/// A counting upload peer with an in-memory remote tree. `whole` plan: one
/// create + one PUT per file, no poll, no receipt read.
pub struct JobPeer {
    pub probes: AtomicUsize,
    pub puts: AtomicUsize,
    pub lists: AtomicUsize,
    pub polls: AtomicUsize,
    pub tree: Mutex<HashMap<String, Vec<(String, u64)>>>,
    pub submitted: Mutex<HashSet<String>>,
    pub probed: Mutex<HashSet<String>>,
    /// Names the server "loses" (never lands in the tree) for the B18 test.
    pub missing: Mutex<HashSet<String>>,
    /// F5: the server stores a renamed copy for these source names.
    pub renames: Mutex<HashMap<String, String>>,
    /// Holds the n-th PUT until released (deterministic interruption tests).
    pub gate_on_put: Mutex<Option<PutGate>>,
    pub fail_whole: Mutex<Option<DomainError>>,
    /// LUP-B1A: while set, every create answers DriveNotFound (target gone).
    pub target_gone: std::sync::atomic::AtomicBool,
}

impl Default for JobPeer {
    fn default() -> Self {
        Self {
            probes: AtomicUsize::new(0),
            puts: AtomicUsize::new(0),
            lists: AtomicUsize::new(0),
            polls: AtomicUsize::new(0),
            tree: Mutex::new(HashMap::new()),
            submitted: Mutex::new(HashSet::new()),
            probed: Mutex::new(HashSet::new()),
            missing: Mutex::new(HashSet::new()),
            renames: Mutex::new(HashMap::new()),
            gate_on_put: Mutex::new(None),
            fail_whole: Mutex::new(None),
            target_gone: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

impl JobPeer {
    pub fn seed_dir(&self, dir: &str, children: Vec<(String, u64)>) {
        self.tree.lock().unwrap().insert(dir.to_string(), children);
    }

    /// Holds the `at`-th PUT (1-based) until the returned sender fires.
    pub fn gate_put(
        &self,
        at: usize,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (enter_tx, enter_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        *self.gate_on_put.lock().unwrap() = Some((at, enter_tx, release_rx));
        (enter_rx, release_tx)
    }

    pub fn requests(&self) -> usize {
        self.probes.load(Relaxed) + self.puts.load(Relaxed) + self.lists.load(Relaxed)
    }
}

impl UploadRemote for JobPeer {
    fn probe_instant<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadPlan> {
        Box::pin(async move {
            self.probes.fetch_add(1, Relaxed);
            if self.target_gone.load(Relaxed) {
                return Err(DomainError::DriveNotFound);
            }
            self.probed
                .lock()
                .unwrap()
                .insert(write.operation.0.clone());
            Ok(UploadPlan::Whole)
        })
    }

    fn commit_instant<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async { Err(DomainError::InvalidInput) })
    }

    fn upload_whole<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
        _: Vec<u8>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            let gate = {
                let mut state = self.gate_on_put.lock().unwrap();
                if state
                    .as_ref()
                    .is_some_and(|(at, _, _)| *at == self.puts.load(Relaxed) + 1)
                {
                    state.take().map(|(_, enter, release)| (enter, release))
                } else {
                    None
                }
            };
            if let Some((enter, release)) = gate {
                let _ = enter.send(());
                let _ = release.await;
            }
            self.puts.fetch_add(1, Relaxed);
            if let Some(error) = self.fail_whole.lock().unwrap().take() {
                return Err(error);
            }
            let dir = write.target.relative_dir.clone();
            let name = write.target.name.clone();
            let stored = self
                .renames
                .lock()
                .unwrap()
                .get(&name)
                .cloned()
                .unwrap_or_else(|| name.clone());
            if !self.missing.lock().unwrap().contains(&name) {
                self.tree
                    .lock()
                    .unwrap()
                    .entry(dir)
                    .or_default()
                    .push((stored, write.size));
            }
            self.submitted
                .lock()
                .unwrap()
                .insert(write.operation.0.clone());
            Ok(UploadReceipt {
                remote_entry_id: EntryId(write.operation.0.clone()),
                final_name: name,
            })
        })
    }

    fn upload_part<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a UploadWrite<'a>,
        _: UploadPart<'a>,
    ) -> TransferFuture<'a, (String, u64, Option<UploadReceipt>)> {
        Box::pin(async { Err(DomainError::InvalidInput) })
    }

    fn get_upload_result<'a>(
        &'a self,
        _: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async move {
            self.polls.fetch_add(1, Relaxed);
            Ok(if self.submitted.lock().unwrap().contains(&operation.0) {
                UploadResult::Confirmed(UploadReceipt {
                    remote_entry_id: EntryId(operation.0.clone()),
                    final_name: "remote.bin".into(),
                })
            } else {
                UploadResult::Absent
            })
        })
    }

    fn upload_remote_ref<'a>(
        &'a self,
        _: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, Option<UploadRemoteRef>> {
        Box::pin(async move {
            Ok(self
                .probed
                .lock()
                .unwrap()
                .contains(&operation.0)
                .then(|| UploadRemoteRef {
                    remote_file_id: Some(operation.0.clone()),
                    task_id: Some(format!("task-{}", operation.0)),
                    receipt: None,
                }))
        })
    }

    fn get_upload_result_by_ref<'a>(
        &'a self,
        _: &'a AccountScope,
        reference: &'a UploadRemoteRef,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async move {
            self.polls.fetch_add(1, Relaxed);
            let named = reference.remote_file_id.clone().unwrap_or_default();
            Ok(if self.submitted.lock().unwrap().contains(&named) {
                UploadResult::Confirmed(UploadReceipt {
                    remote_entry_id: EntryId(named),
                    final_name: "remote.bin".into(),
                })
            } else {
                UploadResult::Absent
            })
        })
    }

    fn list_upload_target<'a>(
        &'a self,
        _: &'a AccountScope,
        _: Option<&'a EntryId>,
        relative_dir: &'a str,
    ) -> TransferFuture<'a, Option<Vec<UploadTargetChild>>> {
        Box::pin(async move {
            self.lists.fetch_add(1, Relaxed);
            Ok(self.tree.lock().unwrap().get(relative_dir).map(|children| {
                children
                    .iter()
                    .map(|(name, size)| UploadTargetChild {
                        name: name.clone(),
                        size: *size,
                        folder: false,
                    })
                    .collect()
            }))
        })
    }
}

/// A small drive remote for the B1A recreate path.
#[derive(Default)]
pub struct JobDrive {
    pub folders: Mutex<HashMap<String, (String, Option<String>)>>, // id -> (name, parent)
    pub deleted: Mutex<HashSet<String>>,
    pub seq: AtomicUsize,
}

impl JobDrive {
    pub fn add(&self, id: &str, name: &str, parent: Option<&str>) {
        self.folders.lock().unwrap().insert(
            id.to_string(),
            (name.to_string(), parent.map(str::to_string)),
        );
    }

    fn entry(&self, id: &str) -> DriveEntry {
        let folders = self.folders.lock().unwrap();
        let (name, _) = folders.get(id).cloned().unwrap_or_default();
        DriveEntry {
            width: None,
            height: None,
            id: EntryId(id.to_string()),
            name,
            kind: EntryKind::Folder,
            category: EntryCategory::Other,
            size_bytes: None,
            content_hash: None,
            modified_at: None,
            created_at: None,
            starred: false,
        }
    }

    fn detail(&self, id: &str) -> DriveEntryDetail {
        let parent = self
            .folders
            .lock()
            .unwrap()
            .get(id)
            .and_then(|(_, parent)| parent.clone());
        let location_path = parent
            .map(|parent| {
                vec![mypikpak_domain::drive::DriveAncestor {
                    id: Some(EntryId(parent)),
                    name: String::new(),
                }]
            })
            .unwrap_or_default();
        DriveEntryDetail {
            entry: self.entry(id),
            location_path,
            created_at: None,
            folder_stats: None,
            add_source: None,
            source_link: None,
        }
    }
}

impl DriveRemote for JobDrive {
    fn list_directory<'a>(
        &'a self,
        _: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> mypikpak_core::drive::DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            let parent = query.parent_id.as_ref().map(|id| id.0.clone());
            let folders = self.folders.lock().unwrap();
            let deleted = self.deleted.lock().unwrap();
            let items: Vec<_> = folders
                .iter()
                .filter(|(id, (_, parent_id))| *parent_id == parent && !deleted.contains(*id))
                .map(|(id, _)| self.entry(id))
                .collect();
            Ok(DrivePage {
                items,
                next_cursor: None,
            })
        })
    }

    fn get_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a EntryId,
    ) -> mypikpak_core::drive::DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async move {
            if self.deleted.lock().unwrap().contains(&id.0)
                || !self.folders.lock().unwrap().contains_key(&id.0)
            {
                return Err(DomainError::DriveNotFound);
            }
            Ok(self.detail(&id.0))
        })
    }

    fn create_folder<'a>(
        &'a self,
        _: &'a AccountScope,
        parent: Option<&'a EntryId>,
        name: &'a str,
    ) -> mypikpak_core::drive::DriveFuture<'a, FolderCreateOutcome> {
        Box::pin(async move {
            if let Some(parent) = parent
                && self.deleted.lock().unwrap().contains(&parent.0)
            {
                return Err(DomainError::DriveNotFound);
            }
            let id = format!("created-{}", self.seq.fetch_add(1, Relaxed));
            self.folders.lock().unwrap().insert(
                id.clone(),
                (name.to_string(), parent.map(|id| id.0.clone())),
            );
            Ok(FolderCreateOutcome::Created(self.entry(&id)))
        })
    }
}

/// F9: counts the completion-observer notifies (`upload_completed`).
struct CountingObserver(Arc<AtomicUsize>);

impl mypikpak_core::transfers::UploadCompletionObserver for CountingObserver {
    // reuse-ignore: test observer counts completion notifies (F9)
    fn upload_completed(&self, _: &AccountScope, _: Option<&EntryId>) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

pub(crate) struct LupFixture {
    pub fixture: upload_common::Fixture,
    pub sid: String,
    pub store: Arc<UploadStore>,
    pub peer: Arc<JobPeer>,
    pub source: Arc<JobSource>,
    pub drive: Arc<JobDrive>,
    pub service: Arc<TransferService>,
    pub completion: Arc<UploadCompletionSlot>,
    /// F9: number of completion-observer notifies of all jobs.
    pub notifies: Arc<AtomicUsize>,
}

impl LupFixture {
    pub async fn new() -> Self {
        Self::with_clock(TestClock::auto()).await
    }

    /// F9: a manual clock keeps the list-throttle window deterministic.
    pub async fn with_clock(clock: Arc<TestClock>) -> Self {
        let fixture = upload_common::Fixture::build(true, true, clock, 0);
        let sid = fixture.login("synthetic-a").await;
        let store = Arc::new(UploadStore::default());
        let peer = Arc::new(JobPeer::default());
        let source = Arc::new(JobSource::default());
        let drive = Arc::new(JobDrive::default());
        let notifies = Arc::new(AtomicUsize::new(0));
        let completion = Arc::new(UploadCompletionSlot::new());
        completion.set(Some(Arc::new(CountingObserver(notifies.clone()))));
        let service = Self::service(&fixture, &store, &peer, &source, &drive, &completion);
        Self {
            fixture,
            sid,
            store,
            peer,
            source,
            drive,
            service,
            completion,
            notifies,
        }
    }

    fn service(
        fixture: &upload_common::Fixture,
        store: &Arc<UploadStore>,
        peer: &Arc<JobPeer>,
        source: &Arc<JobSource>,
        drive: &Arc<JobDrive>,
        completion: &Arc<UploadCompletionSlot>,
    ) -> Arc<TransferService> {
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
                &[
                    (LOGIN_OPERATION, AdapterKind::Fake),
                    (ENQUEUE_OPERATION, AdapterKind::Fake),
                    (UPLOAD_ENQUEUE_OPERATION, AdapterKind::Fake),
                    (UPLOAD_RESULT_OPERATION, AdapterKind::Fake),
                    ("transfer.upload.probe", AdapterKind::Fake),
                    ("transfer.upload.put", AdapterKind::Fake),
                    ("transfer.upload.complete", AdapterKind::Fake),
                    ("drive.list.children", AdapterKind::Fake),
                    ("drive.item.get", AdapterKind::Fake),
                    ("drive.folder.create", AdapterKind::Fake),
                ],
            )
            .unwrap(),
        );
        let drive_service = Arc::new(DriveService::new(
            capability.clone(),
            fixture.session.clone(),
            Some(drive.clone()),
        ));
        TransferService::with_uploads(
            capability,
            fixture.session.clone(),
            Some(fixture.remote.clone()),
            Some(store.clone()),
            Arc::new(fixture.fs.clone()),
            fixture.clock.clone(),
            0,
            Some(UploadAssembly {
                source: source.clone(),
                remote: peer.clone(),
                drive: drive_service,
                completion: completion.clone(),
                cloud: None,
                trash: None,
            }),
            None,
        )
    }

    /// Drop the engine and rebuild it from the same store (LUP-B13).
    pub fn reopen(&mut self) {
        self.service = Self::service(
            &self.fixture,
            &self.store,
            &self.peer,
            &self.source,
            &self.drive,
            &self.completion,
        );
    }

    pub async fn admit(
        &self,
        request: &str,
        grants: &[&str],
    ) -> Result<mypikpak_domain::transfers::UploadAdmission, DomainError> {
        self.service
            .enqueue_upload(
                &self.sid,
                UploadInput {
                    request_id: request.into(),
                    grants: grants
                        .iter()
                        .map(|id| SourceGrantId((*id).into()))
                        .collect(),
                    target: None,
                },
            )
            .await
    }

    pub async fn folders(&self) -> mypikpak_core::transfers::UploadFoldersView {
        self.service.upload_folders(&self.sid).await.unwrap()
    }

    pub async fn control(
        &self,
        action: mypikpak_core::transfers::FolderControlAction,
        ids: &[&str],
    ) -> mypikpak_core::transfers::UploadFoldersView {
        self.service
            .control_upload_folders(
                &self.sid,
                action,
                ids.iter().map(|id| (*id).to_string()).collect(),
            )
            .await
            .unwrap()
    }

    /// Wait until the folders view satisfies the predicate.
    pub async fn wait_folders(
        &self,
        predicate: impl Fn(&mypikpak_core::transfers::UploadFoldersView) -> bool,
    ) -> mypikpak_core::transfers::UploadFoldersView {
        for _ in 0..50_000 {
            let view = self.folders().await;
            if predicate(&view) {
                return view;
            }
            tokio::task::yield_now().await;
        }
        panic!("folders condition not reached");
    }
}

pub fn flat_files(count: usize) -> Vec<JobFile> {
    (0..count)
        .map(|index| JobFile {
            rel_dir: String::new(),
            name: format!("img-{index:05}.jpg"),
            size: 6,
        })
        .collect()
}

#![allow(dead_code)]
//! LUP L1 integration fixture: a folder-job source, a counting upload peer
//! and a small drive remote, over the shared in-memory upload store.

#[path = "../upload_common/mod.rs"]
pub(crate) mod upload_common;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{DriveRemote, DriveService},
    session::LOGIN_OPERATION,
    transfers::{
        ENQUEUE_OPERATION, TransferService, UPLOAD_ENQUEUE_OPERATION, UPLOAD_RESULT_OPERATION,
        UploadAnswer, UploadAssembly, UploadCompletionSlot, UploadInput, UploadPace,
        ports::{
            FolderCount, FolderDirEntry, FolderJobSource, FolderPortion, FolderPortionFile,
            ListingStamp, ResolvedUpload, SourceGrants, TransferFuture, UploadPart, UploadPlan,
            UploadRemote, UploadRemoteRef, UploadResult, UploadTargetListing, UploadWrite,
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
    pub folder_dirs_calls: std::sync::atomic::AtomicUsize,
    /// F23: the next portion walk panics once inside the spawned task.
    pub panic_portion_once: std::sync::atomic::AtomicBool,
    /// F17: the next portion walk fails with this error.
    pub portion_error: Mutex<Option<DomainError>>,
    pub fingerprint_unreadable: std::sync::atomic::AtomicBool,
    /// LUPB3-3: the next core count waits for the release, then fails.
    pub count_gate: Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            tokio::sync::oneshot::Receiver<()>,
        )>,
    >,
    pub portion_gate: Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            tokio::sync::oneshot::Receiver<()>,
        )>,
    >,
    /// LUPB4-2: overrides the file count returned by `count_folder`.
    pub count_override: Mutex<Option<u64>>,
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

    pub fn alias_folder(&self, original: &str, alias: &str) {
        let mut folders = self.folders.lock().unwrap();
        let folder = folders[original].clone();
        folders.insert(alias.to_owned(), folder);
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

    fn size_of(&self, path: &str) -> Option<u64> {
        let folders = self.folders.lock().unwrap();
        folders
            .values()
            .find_map(|folder| {
                let inner = path.strip_prefix(folder.root.as_str())?.strip_prefix('/')?;
                folder.files.iter().find(|file| file.cursor_path() == inner)
            })
            .map(|file| file.size)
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
        let gate = self.count_gate.lock().unwrap().take();
        let count_override = *self.count_override.lock().unwrap();
        Box::pin(async move {
            if let Some((entered, release)) = gate {
                let _ = entered.send(());
                let _ = release.await;
                return Err(DomainError::SourceUnreadable);
            }
            let folder = folder.ok_or(DomainError::SourceUnreadable)?;
            Ok(FolderCount {
                files: count_override.unwrap_or(folder.files.len() as u64),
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
        let gate = self.portion_gate.lock().unwrap().take();
        Box::pin(async move {
            if let Some((entered, release)) = gate {
                let _ = entered.send(());
                let _ = release.await;
            }
            if panic_once {
                panic!("synthetic portion panic");
            }
            if let Some(error) = error {
                return Err(error);
            }
            let folder = folder.ok_or(DomainError::SourceUnreadable)?;
            let mut files: Vec<&JobFile> = folder.files.iter().collect();
            files.sort_by_key(|a| a.cursor_path());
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

    fn folder_portion_for_paths<'a>(
        &'a self,
        root: &'a PrivatePath,
        paths: &'a [String],
    ) -> TransferFuture<'a, Vec<FolderPortionFile>> {
        Box::pin(async move {
            let folder = self
                .folder_by_root(&root.0)
                .ok_or(DomainError::SourceUnreadable)?;
            Ok(paths
                .iter()
                .filter_map(|path| {
                    let file = folder
                        .files
                        .iter()
                        .find(|file| &file.cursor_path() == path)?;
                    Some(FolderPortionFile {
                        path: PrivatePath(format!("{}/{path}", folder.root)),
                        name: file.name.clone(),
                        relative_dir: file.rel_dir.clone(),
                        ordinal: 0,
                        fingerprint: synthetic_fingerprint(file.size),
                    })
                })
                .collect())
        })
    }

    fn folder_dirs<'a>(&'a self, root: &'a PrivatePath) -> TransferFuture<'a, Vec<String>> {
        self.folder_dirs_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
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

    fn fingerprint<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, SourceFingerprint> {
        Box::pin(async move {
            if self.fingerprint_unreadable.load(Relaxed) || path.0 == "private/unreadable-single" {
                Err(DomainError::SourceUnreadable)
            } else {
                Ok(synthetic_fingerprint(self.size_of(&path.0).unwrap_or(6)))
            }
        })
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

/// The files of every remote folder with their sizes.
type Tree = Arc<Mutex<HashMap<String, Vec<(String, u64)>>>>;

/// A counting upload peer with an in-memory remote tree. `whole` plan: one
/// create + one PUT per file, no poll, no receipt read.
pub struct JobPeer {
    pub probes: AtomicUsize,
    pub puts: AtomicUsize,
    pub lists: AtomicUsize,
    pub polls: AtomicUsize,
    pub tree: Tree,
    pub submitted: Arc<Mutex<HashSet<String>>>,
    pub crash_cuts: Option<Arc<upload_common::CrashCuts>>,
    pub instant_name: Option<String>,
    pub probed: Mutex<HashSet<String>>,
    /// Names the server "loses" (never lands in the tree) for the B18 test.
    pub missing: Mutex<HashSet<String>>,
    /// F5: the server stores a renamed copy for these source names.
    pub renames: Mutex<HashMap<String, String>>,
    /// Names whose PUT fails for good, every time.
    pub refused: Mutex<HashSet<String>>,
    /// Holds the n-th PUT until released (deterministic interruption tests).
    pub gate_on_put: Mutex<Option<PutGate>>,
    /// Holds the answer of the n-th list, which was read before the hold.
    pub gate_on_list: Mutex<Option<PutGate>>,
    /// Holds the n-th reconcile query until released (late-answer tests).
    pub gate_on_reconcile: Mutex<Option<PutGate>>,
    pub reconcile_answer: Mutex<Option<UploadAnswer>>,
    pub fail_whole: Mutex<Option<DomainError>>,
    /// LUP-B1A: while set, every create answers DriveNotFound (target gone).
    pub target_gone: std::sync::atomic::AtomicBool,
    /// LUP L2: asks the gate before each create and tells it every answer, as
    /// the real provider does. Without it the gate is open from the start.
    pub paced: bool,
    pub pace: Mutex<Option<Arc<UploadPace>>>,
    /// The answers of the next creates of a paced peer, instead of a success.
    pub refusals: Mutex<VecDeque<(UploadAnswer, DomainError)>>,
    /// No request of a paced peer gets an answer; `lost` counts them.
    pub offline: AtomicBool,
    pub lost: AtomicUsize,
    /// LUP-B29: folders whose list the server never answers properly.
    pub unreadable: Mutex<HashSet<String>>,
}

impl Default for JobPeer {
    fn default() -> Self {
        Self {
            probes: AtomicUsize::new(0),
            puts: AtomicUsize::new(0),
            lists: AtomicUsize::new(0),
            polls: AtomicUsize::new(0),
            tree: Arc::default(),
            submitted: Arc::default(),
            crash_cuts: None,
            instant_name: None,
            probed: Mutex::new(HashSet::new()),
            missing: Mutex::new(HashSet::new()),
            renames: Mutex::new(HashMap::new()),
            refused: Mutex::new(HashSet::new()),
            gate_on_put: Mutex::new(None),
            gate_on_list: Mutex::new(None),
            gate_on_reconcile: Mutex::new(None),
            reconcile_answer: Mutex::new(None),
            fail_whole: Mutex::new(None),
            target_gone: std::sync::atomic::AtomicBool::new(false),
            paced: false,
            pace: Mutex::new(None),
            refusals: Mutex::default(),
            offline: AtomicBool::new(false),
            lost: AtomicUsize::new(0),
            unreadable: Mutex::default(),
        }
    }
}

fn arm_gate(
    gate: &Mutex<Option<PutGate>>,
    at: usize,
) -> (
    tokio::sync::oneshot::Receiver<()>,
    tokio::sync::oneshot::Sender<()>,
) {
    let (enter_tx, enter_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    *gate.lock().unwrap() = Some((at, enter_tx, release_rx));
    (enter_rx, release_tx)
}

async fn hold_at_gate(gate: &Mutex<Option<PutGate>>, call: usize) {
    let armed = {
        let mut gate = gate.lock().unwrap();
        if gate.as_ref().is_some_and(|(at, _, _)| *at == call) {
            gate.take()
        } else {
            None
        }
    };
    if let Some((_, enter, release)) = armed {
        let _ = enter.send(());
        let _ = release.await;
    }
}

impl JobPeer {
    async fn crash_cut(&self, label: &'static str) {
        if let Some(release) = self.crash_cuts.as_ref().and_then(|cuts| cuts.after(label)) {
            let _ = release.await;
        }
    }

    pub fn gate(&self) -> Arc<UploadPace> {
        self.pace.lock().unwrap().clone().expect("a bound gate")
    }

    fn tell(&self, file: &OperationId, answer: UploadAnswer) {
        if self.paced {
            self.gate().report(file, answer);
        }
    }

    /// A request of a paced peer without a network.
    fn reach(&self) -> Result<(), DomainError> {
        if self.offline.load(Relaxed) {
            self.lost.fetch_add(1, Relaxed);
            return Err(DomainError::NetworkFailed);
        }
        Ok(())
    }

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
        arm_gate(&self.gate_on_put, at)
    }

    /// Holds the answer of the `at`-th list (1-based) until the returned sender fires.
    pub fn gate_list(
        &self,
        at: usize,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        arm_gate(&self.gate_on_list, at)
    }

    /// Holds the `at`-th reconcile (1-based) until the returned sender fires.
    pub fn gate_reconcile(
        &self,
        at: usize,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        arm_gate(&self.gate_on_reconcile, at)
    }

    pub fn requests(&self) -> usize {
        self.probes.load(Relaxed) + self.puts.load(Relaxed) + self.lists.load(Relaxed)
    }
}

impl UploadRemote for JobPeer {
    fn bind_pace(&self, pace: Arc<UploadPace>) {
        if !self.paced {
            let earlier = OperationId("earlier".into());
            if pace.admit(&earlier) {
                pace.report(&earlier, UploadAnswer::Stored);
                pace.end(&earlier, true);
            }
        }
        *self.pace.lock().unwrap() = Some(pace);
    }

    fn find_landed_upload<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, Option<UploadReceipt>> {
        Box::pin(async move {
            self.reach()?;
            let receipt = self
                .tree
                .lock()
                .unwrap()
                .get(&write.target.relative_dir)
                .is_some_and(|children| children.contains(&(write.target.name.clone(), write.size)))
                .then(|| UploadReceipt {
                    remote_entry_id: EntryId(format!("remote-{}", write.operation.0)),
                    final_name: write.target.name.clone(),
                });
            self.crash_cut("reconcile intent").await;
            Ok(receipt)
        })
    }

    fn probe_instant<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadPlan> {
        Box::pin(async move {
            if self.paced {
                let _pass = self.gate().pass(write.operation).await?;
                self.probes.fetch_add(1, Relaxed);
                if self.reach().is_err() {
                    self.tell(write.operation, UploadAnswer::NoResponse);
                    // Nobody knows whether this create has landed.
                    return Err(DomainError::OutcomeUnknown);
                }
                let refusal = self.refusals.lock().unwrap().pop_front();
                if let Some((answer, error)) = refusal {
                    self.tell(write.operation, answer);
                    return Err(error);
                }
                self.tell(write.operation, UploadAnswer::Answered);
            } else {
                self.probes.fetch_add(1, Relaxed);
            }
            if self.target_gone.load(Relaxed) {
                return Err(DomainError::DriveNotFound);
            }
            self.probed
                .lock()
                .unwrap()
                .insert(write.operation.0.clone());
            let instant = self.instant_name.as_deref() == Some(write.target.name.as_str());
            if instant {
                self.tree
                    .lock()
                    .unwrap()
                    .entry(write.target.relative_dir.clone())
                    .or_default()
                    .push((write.target.name.clone(), write.size));
                self.submitted
                    .lock()
                    .unwrap()
                    .insert(write.operation.0.clone());
            }
            self.crash_cut("create").await;
            Ok(if instant {
                UploadPlan::InstantHit
            } else {
                UploadPlan::Whole
            })
        })
    }

    fn commit_instant<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            self.crash_cut("commit instant").await;
            Ok(UploadReceipt {
                remote_entry_id: EntryId(write.operation.0.clone()),
                final_name: write.target.name.clone(),
            })
        })
    }

    fn upload_whole<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
        _: Vec<u8>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            hold_at_gate(&self.gate_on_put, self.puts.load(Relaxed) + 1).await;
            if let Err(error) = self.reach() {
                self.tell(write.operation, UploadAnswer::NoResponse);
                return Err(error);
            }
            self.puts.fetch_add(1, Relaxed);
            if let Some(error) = self.fail_whole.lock().unwrap().take() {
                return Err(error);
            }
            if self.refused.lock().unwrap().contains(&write.target.name) {
                self.tell(write.operation, UploadAnswer::Answered);
                return Err(DomainError::FileFailed);
            }
            self.tell(write.operation, UploadAnswer::Stored);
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
            self.crash_cut("put").await;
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
            let call = self.polls.fetch_add(1, Relaxed) + 1;
            hold_at_gate(&self.gate_on_reconcile, call).await;
            if let Some(answer) = self.reconcile_answer.lock().unwrap().take() {
                self.tell(operation, answer);
            }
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
            let reference =
                self.probed
                    .lock()
                    .unwrap()
                    .contains(&operation.0)
                    .then(|| UploadRemoteRef {
                        remote_file_id: Some(operation.0.clone()),
                        task_id: Some(format!("task-{}", operation.0)),
                        receipt: None,
                    });
            self.crash_cut("read create references").await;
            Ok(reference)
        })
    }

    fn get_upload_result_by_ref<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a OperationId,
        reference: &'a UploadRemoteRef,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async move {
            self.polls.fetch_add(1, Relaxed);
            self.reach()?;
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
    ) -> TransferFuture<'a, Option<UploadTargetListing>> {
        Box::pin(async move {
            let call = self.lists.fetch_add(1, Relaxed) + 1;
            self.reach()?;
            if self.unreadable.lock().unwrap().contains(relative_dir) {
                return Err(DomainError::NetworkFailed);
            }
            let listing =
                self.tree
                    .lock()
                    .unwrap()
                    .get(relative_dir)
                    .map(|children| UploadTargetListing {
                        folder: Some(EntryId(relative_dir.to_owned())),
                        entries: children
                            .iter()
                            .map(|(name, size)| listed_file(relative_dir, name, *size))
                            .collect(),
                    });
            hold_at_gate(&self.gate_on_list, call).await;
            self.crash_cut("list destination").await;
            Ok(listing)
        })
    }
}

/// A small drive remote for the B1A recreate path.
#[derive(Default)]
pub struct JobDrive {
    pub folders: Mutex<HashMap<String, (String, Option<String>)>>, // id -> (name, parent)
    pub deleted: Mutex<HashSet<String>>,
    pub seq: AtomicUsize,
    /// Every request to the drive (LUP-B17).
    pub requests: AtomicUsize,
    pub create_gate: Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            tokio::sync::oneshot::Receiver<()>,
        )>,
    >,
    /// LUPB4-2: the next `create_folder` call fails once with this error.
    pub fail_create: Mutex<Option<DomainError>>,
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
            self.requests.fetch_add(1, Relaxed);
            let parent = query.parent_id.as_ref().map(|id| id.0.clone());
            let folders = self.folders.lock().unwrap();
            let deleted = self.deleted.lock().unwrap();
            let ids: Vec<_> = folders
                .iter()
                .filter(|(id, (_, parent_id))| *parent_id == parent && !deleted.contains(*id))
                .map(|(id, _)| id.clone())
                .collect();
            drop(deleted);
            drop(folders);
            let items = ids.iter().map(|id| self.entry(id)).collect();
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
            self.requests.fetch_add(1, Relaxed);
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
            self.requests.fetch_add(1, Relaxed);
            let gate = self.create_gate.lock().unwrap().take();
            if let Some((entered, release)) = gate {
                let _ = entered.send(());
                let _ = release.await;
            }
            if let Some(error) = self.fail_create.lock().unwrap().take() {
                return Err(error);
            }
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

fn listed_file(dir: &str, name: &str, size: u64) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(format!("{dir}/{name}")),
        name: name.to_owned(),
        kind: EntryKind::File,
        category: EntryCategory::Other,
        size_bytes: Some(size),
        content_hash: None,
        modified_at: None,
        created_at: None,
        starred: false,
    }
}

/// LIB-B68: what the engine gave to the index: `(folder, rows)` per listing.
#[derive(Default)]
pub struct IndexNotes {
    pub listings: Mutex<Vec<(String, usize)>>,
    pub job_ends: AtomicUsize,
}

/// F9: counts the completion-observer notifies (`upload_completed`).
struct CountingObserver(Arc<AtomicUsize>, Arc<IndexNotes>);

impl mypikpak_core::transfers::UploadCompletionObserver for CountingObserver {
    // reuse-ignore: test observer counts completion notifies (F9)
    fn upload_completed(&self, _: &AccountScope, _: Option<&EntryId>) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn upload_job_ended(&self, account: &AccountScope, target: Option<&EntryId>) {
        self.1.job_ends.fetch_add(1, Relaxed);
        self.upload_completed(account, target);
    }

    fn listing_started(&self, _: &AccountScope) -> Option<ListingStamp> {
        Some(ListingStamp::default())
    }

    fn folder_listed<'a>(
        &'a self,
        _: &'a AccountScope,
        listing: &'a UploadTargetListing,
        _: ListingStamp,
    ) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            let folder = listing.folder.as_ref().map(|id| id.0.clone());
            self.1
                .listings
                .lock()
                .unwrap()
                .push((folder.unwrap_or_default(), listing.entries.len()));
        })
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
    pub index: Arc<IndexNotes>,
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
        let index = Arc::new(IndexNotes::default());
        completion.set(Some(Arc::new(CountingObserver(
            notifies.clone(),
            index.clone(),
        ))));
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
            index,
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

    pub fn instrument_crash_cuts(
        &mut self,
        cuts: Arc<upload_common::CrashCuts>,
        instant_name: String,
    ) {
        *self.store.crash_cuts.lock().unwrap() = Some(cuts.clone());
        self.peer = Arc::new(JobPeer {
            crash_cuts: Some(cuts),
            instant_name: Some(instant_name),
            ..JobPeer::default()
        });
        self.reopen();
    }

    /// LUP L2: a peer that asks the gate and reports to it. The clock is
    /// manual: a closed gate opens only when a test moves the time.
    pub async fn paced() -> Self {
        let mut fx = Self::with_clock(TestClock::manual()).await;
        fx.peer = Arc::new(JobPeer {
            paced: true,
            ..JobPeer::default()
        });
        fx.reopen();
        fx
    }

    // Only the fake cloud tree and its receipt index survive the process.
    pub fn reopen_after_crash(&mut self) {
        self.peer = Arc::new(JobPeer {
            tree: self.peer.tree.clone(),
            submitted: self.peer.submitted.clone(),
            instant_name: self.peer.instant_name.clone(),
            ..JobPeer::default()
        });
        self.reopen();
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
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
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

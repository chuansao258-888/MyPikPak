#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "../../core/tests/session_common/mod.rs"]
#[allow(dead_code, unused_imports)]
mod session_common;

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;

use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::capability::{AdapterKind, CapabilityService};
use mypikpak_core::drive::{
    COPY_OPERATION, CREATE_FOLDER_OPERATION, DriveFuture, DriveRemote, DriveService,
    FACET_OPERATION, GET_OPERATION, LIST_OPERATION, MOVE_OPERATION, MoveHints, RENAME_OPERATION,
    ReconcileOutcome, STAR_OPERATION, batch_rate_limit,
};
use mypikpak_core::library::organize::{
    OrganizeCloud, OrganizeCloudEntry, OrganizeEntryResult, OrganizeFuture,
    OrganizeMutationOutcome, OrganizePlanStart,
};
use mypikpak_core::library::ports::{CloudEntry, CloudWritePort, LibraryFuture, StagingPort};
use mypikpak_core::library::subtitle::{
    PickedSubtitle, SubtitlePorts, SubtitleQuery, SubtitleSourcePort,
};
use mypikpak_core::library::{
    LibraryService, LibraryStore, LibrarySyncQueue, SyncNotifier, SyncStats,
};
use mypikpak_core::session::LOGIN_OPERATION;
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveAncestor, DriveEntry, DriveEntryDetail, DriveEntryHead,
        DriveListQuery, DrivePage, EntryCategory, EntryId, EntryKind, FilterCategory,
        FolderCreateOutcome, MutationOutcome,
    },
    error::DomainError,
    library::{
        OrganizeDecision, OrganizeEntryOutcome, OrganizeIssueOutcome, OrganizeJournalEntry,
        OrganizeNoticeReason, OrganizeProgressEvent, OrganizeReason, OrganizeRun,
        OrganizeRunCounts, OrganizeRunStatus, OrganizeStatusView, OrganizeUndoLeftReason,
        OrganizeUndoResult, UploadOutcome,
    },
    session::AccountScope,
    transfers::SourceGrantId,
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};
use session_common::{Fixture, SessionService, login};
use tokio::sync::{
    Notify,
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    oneshot,
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

const FUTURE_TIME: &str = "2099-01-01T00:00:00Z";
const PAST_TIME: &str = "2000-01-01T00:00:00Z";

#[derive(Clone)]
struct Node {
    parent: Option<String>,
    name: String,
    folder: bool,
    created_at: Option<String>,
}

#[derive(Clone, Copy)]
enum Fault {
    Error(DomainError),
    UnknownCarried,
}

struct Gate {
    entered: oneshot::Sender<()>,
    release: oneshot::Receiver<()>,
}

struct GateHandle {
    entered: oneshot::Receiver<()>,
    release: oneshot::Sender<()>,
}

#[derive(Default)]
struct CloudState {
    nodes: HashMap<String, Node>,
    seq: u64,
    requests: usize,
    writes: usize,
    lists: usize,
    list_pages: usize,
    get_entries: usize,
    receipt_lookups: usize,
    reconciliations: usize,
    heads: usize,
    user_writes: u64,
    head_error: Option<DomainError>,
    list_error_at_page: Option<(usize, DomainError)>,
    get_entry_errors: VecDeque<DomainError>,
    move_apply_then_unknown: bool,
    create_unknown_before_apply: bool,
    receipts: HashMap<String, Vec<OrganizeEntryResult>>,
    faults: VecDeque<Fault>,
    trashed: Vec<String>,
}

/// LIB-B68: what `read_folder` was asked for. It writes into the index at
/// `path`; without one the cloud cannot read a folder.
#[derive(Default)]
struct FolderReads {
    path: Option<PathBuf>,
    asked: Vec<String>,
    unreadable: HashMap<String, DomainError>,
    running: usize,
    most_at_once: usize,
    /// Asked while there was no `path`.
    declined: usize,
}

struct FakeCloud {
    state: Mutex<CloudState>,
    reads: Mutex<FolderReads>,
    gates: Mutex<VecDeque<Gate>>,
    crash_before: Mutex<Option<usize>>,
    crash_after: Mutex<Option<usize>>,
    crash_tx: Mutex<Option<UnboundedSender<()>>>,
    crashed: Arc<AtomicBool>,
}

impl FakeCloud {
    fn new() -> Self {
        Self {
            state: Mutex::new(CloudState::default()),
            reads: Mutex::new(FolderReads::default()),
            gates: Mutex::new(VecDeque::new()),
            crash_before: Mutex::new(None),
            crash_after: Mutex::new(None),
            crash_tx: Mutex::new(None),
            crashed: Arc::new(AtomicBool::new(false)),
        }
    }

    fn set_crash_sender(&self, sender: UnboundedSender<()>) {
        *lock(&self.crash_tx) = Some(sender);
    }

    fn add_node(
        &self,
        id: &str,
        parent: Option<&str>,
        name: &str,
        folder: bool,
        created_at: Option<&str>,
    ) {
        lock(&self.state).nodes.insert(
            id.to_owned(),
            Node {
                parent: parent.map(str::to_owned),
                name: name.to_owned(),
                folder,
                created_at: created_at.map(str::to_owned),
            },
        );
    }

    fn node(&self, id: &str) -> Option<Node> {
        lock(&self.state).nodes.get(id).cloned()
    }

    fn parent_of(&self, id: &str) -> Option<String> {
        self.node(id).and_then(|node| node.parent)
    }

    fn remove_node(&self, id: &str) {
        lock(&self.state).nodes.remove(id);
    }

    fn set_node_parent(&self, id: &str, parent: &str) {
        let mut state = lock(&self.state);
        if let Some(node) = state.nodes.get_mut(id) {
            node.parent = Some(parent.to_owned());
            state.user_writes += 1;
        }
    }

    fn children_of(&self, parent: &str) -> Vec<(String, Node)> {
        lock(&self.state)
            .nodes
            .iter()
            .filter(|(_, node)| node.parent.as_deref() == Some(parent))
            .map(|(id, node)| (id.clone(), node.clone()))
            .collect()
    }

    /// The folders that were read since the last call, sorted.
    fn take_reads(&self) -> Vec<String> {
        let mut asked = std::mem::take(&mut lock(&self.reads).asked);
        asked.sort();
        asked
    }

    fn refuse_reads(&self, id: &str, error: DomainError) {
        lock(&self.reads).unreadable.insert(id.to_owned(), error);
    }

    fn write_folder_to_index(&self, path: &Path, folder_id: &str) {
        let conn = Connection::open(path).unwrap();
        conn.execute(
            "DELETE FROM search_index_entries WHERE account_scope='a' AND generation=1 AND parent_id=?1",
            [folder_id],
        )
        .unwrap();
        for (id, node) in self.children_of(folder_id) {
            conn.execute(
                "DELETE FROM search_index_entries WHERE account_scope='a' AND generation=1 AND entry_id=?1",
                [&id],
            )
            .unwrap();
            let category = match (node.folder, node.name.ends_with(".jpg")) {
                (true, _) => "folder",
                (false, true) => "image",
                (false, false) => "video",
            };
            insert_index_row(
                path,
                &id,
                Some(folder_id),
                &node.name,
                node.folder,
                category,
                None,
            );
        }
        cover_index_folder(path, folder_id);
    }

    fn request_count(&self) -> usize {
        lock(&self.state).requests
    }

    fn write_count(&self) -> usize {
        lock(&self.state).writes
    }

    fn list_count(&self) -> usize {
        lock(&self.state).lists
    }

    fn list_page_count(&self) -> usize {
        lock(&self.state).list_pages
    }

    fn get_entry_count(&self) -> usize {
        lock(&self.state).get_entries
    }

    fn reset_requests(&self) {
        let mut state = lock(&self.state);
        state.requests = 0;
        state.lists = 0;
        state.list_pages = 0;
        state.get_entries = 0;
    }

    fn note_write(&self) {
        lock(&self.state).writes += 1;
    }

    fn trashed(&self) -> Vec<String> {
        lock(&self.state).trashed.clone()
    }

    fn clear_receipts(&self) {
        lock(&self.state).receipts.clear();
    }

    fn arm_gate(&self) -> GateHandle {
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        lock(&self.gates).push_back(Gate {
            entered: entered_tx,
            release: release_rx,
        });
        GateHandle {
            entered: entered_rx,
            release: release_tx,
        }
    }

    fn push_fault(&self, fault: Fault) {
        lock(&self.state).faults.push_back(fault);
    }

    fn arm_crash_before(&self, index: usize) {
        *lock(&self.crash_before) = Some(index);
    }

    fn arm_crash_after(&self, index: usize) {
        *lock(&self.crash_after) = Some(index);
    }

    fn freeze_crashes(&self) {
        *lock(&self.crash_before) = None;
        *lock(&self.crash_after) = None;
    }

    fn trip(&self, index: usize, side: &str) -> ! {
        self.crashed.store(true, Ordering::SeqCst);
        let sender = lock(&self.crash_tx).clone();
        if let Some(tx) = sender {
            let _ = tx.send(());
        }
        panic!("injected crash {side} request {index}");
    }

    fn hit_before(&self, index: usize) {
        if *lock(&self.crash_before) == Some(index) {
            self.trip(index, "before");
        }
    }

    fn hit_after(&self, index: usize) {
        if *lock(&self.crash_after) == Some(index) {
            self.trip(index, "after");
        }
    }

    fn next_request(&self) -> usize {
        let mut state = lock(&self.state);
        state.requests += 1;
        state.requests
    }

    async fn pass_gate(&self) {
        let gate = lock(&self.gates).pop_front();
        if let Some(gate) = gate {
            let _ = gate.entered.send(());
            let _ = gate.release.await;
        }
    }

    fn apply_create(state: &mut CloudState, parent: &str, name: &str) -> OrganizeMutationOutcome {
        if !state.nodes.get(parent).is_some_and(|node| node.folder) {
            return OrganizeMutationOutcome::Failed;
        }
        let taken = state.nodes.values().any(|node| {
            node.folder
                && node.parent.as_deref() == Some(parent)
                && node.name.eq_ignore_ascii_case(name)
        });
        if taken {
            return OrganizeMutationOutcome::Failed;
        }
        state.seq += 1;
        let id = format!("made-{}", state.seq);
        state.nodes.insert(
            id.clone(),
            Node {
                parent: Some(parent.to_owned()),
                name: name.to_owned(),
                folder: true,
                created_at: Some(FUTURE_TIME.to_owned()),
            },
        );
        OrganizeMutationOutcome::Succeeded {
            entry_id: Some(id),
            final_name: Some(name.to_owned()),
        }
    }

    fn apply_move(state: &mut CloudState, entry_id: &str, target: &str) -> OrganizeMutationOutcome {
        if !state.nodes.get(target).is_some_and(|node| node.folder) {
            return OrganizeMutationOutcome::Failed;
        }
        let Some(node) = state.nodes.get_mut(entry_id) else {
            return OrganizeMutationOutcome::Failed;
        };
        node.parent = Some(target.to_owned());
        OrganizeMutationOutcome::Succeeded {
            entry_id: Some(entry_id.to_owned()),
            final_name: None,
        }
    }

    fn apply_trash(state: &mut CloudState, entry_id: &str) -> OrganizeMutationOutcome {
        if state.nodes.remove(entry_id).is_some() {
            state.trashed.push(entry_id.to_owned());
            OrganizeMutationOutcome::Succeeded {
                entry_id: Some(entry_id.to_owned()),
                final_name: None,
            }
        } else {
            OrganizeMutationOutcome::Failed
        }
    }

    fn fault(&self) -> Option<Fault> {
        lock(&self.state).faults.pop_front()
    }
}

impl OrganizeCloud for FakeCloud {
    fn user_write_version(&self) -> Option<u64> {
        Some(lock(&self.state).user_writes)
    }

    fn create_folder<'a>(
        &'a self,
        _session: &'a str,
        request_id: &'a str,
        parent: &'a str,
        name: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            let index = self.next_request();
            self.note_write();
            self.hit_before(index);
            self.pass_gate().await;
            let fault = self.fault();
            if let Some(Fault::Error(error)) = fault {
                return Err(error);
            }
            let outcome = {
                let mut state = lock(&self.state);
                let applied = Self::apply_create(&mut state, parent, name);
                if matches!(
                    applied,
                    OrganizeMutationOutcome::Succeeded { .. } | OrganizeMutationOutcome::Unknown
                ) {
                    let entry_id = match &applied {
                        OrganizeMutationOutcome::Succeeded {
                            entry_id: Some(id), ..
                        } => id.clone(),
                        _ => String::new(),
                    };
                    state.receipts.insert(
                        request_id.to_owned(),
                        vec![OrganizeEntryResult {
                            entry_id,
                            outcome: applied.clone(),
                        }],
                    );
                }
                applied
            };
            self.hit_after(index);
            if matches!(fault, Some(Fault::UnknownCarried)) {
                Ok(OrganizeMutationOutcome::Unknown)
            } else {
                Ok(outcome)
            }
        })
    }

    fn rename_folder<'a>(
        &'a self,
        _session: &'a str,
        _request_id: &'a str,
        id: &'a str,
        name: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            let index = self.next_request();
            self.note_write();
            self.hit_before(index);
            let result = {
                let mut state = lock(&self.state);
                let parent = state
                    .nodes
                    .get(id)
                    .ok_or(DomainError::DriveNotFound)?
                    .parent
                    .clone();
                if state
                    .nodes
                    .values()
                    .any(|node| node.parent == parent && node.name == name)
                {
                    OrganizeMutationOutcome::Failed
                } else {
                    state.nodes.get_mut(id).unwrap().name = name.to_owned();
                    OrganizeMutationOutcome::Succeeded {
                        entry_id: Some(id.to_owned()),
                        final_name: Some(name.to_owned()),
                    }
                }
            };
            self.hit_after(index);
            Ok(result)
        })
    }

    fn move_entries<'a>(
        &'a self,
        _session: &'a str,
        request_id: &'a str,
        entries: &'a [OrganizeCloudEntry],
        target: &'a str,
        _target_head: Option<&'a OrganizeCloudEntry>,
        _user_write_version: Option<u64>,
    ) -> OrganizeFuture<'a, Vec<OrganizeEntryResult>> {
        Box::pin(async move {
            let index = self.next_request();
            self.note_write();
            self.hit_before(index);
            self.pass_gate().await;
            let fault = self.fault();
            if let Some(Fault::Error(error)) = fault {
                return Err(error);
            }
            let partial = *lock(&self.crash_after) == Some(index) && entries.len() > 1;
            let applied_count = if partial {
                entries.len().div_ceil(2)
            } else {
                entries.len()
            };
            let outcome = {
                let mut state = lock(&self.state);
                let mut results = Vec::with_capacity(entries.len());
                for (pos, entry) in entries.iter().enumerate() {
                    if pos >= applied_count {
                        continue;
                    }
                    let applied = Self::apply_move(&mut state, &entry.entry_id, target);
                    results.push(OrganizeEntryResult {
                        entry_id: entry.entry_id.clone(),
                        outcome: applied,
                    });
                }
                if results.iter().any(|result| {
                    matches!(result.outcome, OrganizeMutationOutcome::Succeeded { .. })
                }) {
                    state
                        .receipts
                        .insert(request_id.to_owned(), results.clone());
                }
                results
            };
            self.hit_after(index);
            if matches!(fault, Some(Fault::UnknownCarried)) {
                Ok(outcome
                    .into_iter()
                    .map(|mut result| {
                        if matches!(result.outcome, OrganizeMutationOutcome::Succeeded { .. }) {
                            result.outcome = OrganizeMutationOutcome::Unknown;
                        }
                        result
                    })
                    .collect())
            } else {
                Ok(outcome)
            }
        })
    }

    fn trash_entry<'a>(
        &'a self,
        _session: &'a str,
        request_id: &'a str,
        entry_id: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            let index = self.next_request();
            self.note_write();
            self.hit_before(index);
            let outcome = {
                let mut state = lock(&self.state);
                let applied = Self::apply_trash(&mut state, entry_id);
                if matches!(applied, OrganizeMutationOutcome::Succeeded { .. }) {
                    let made_id = match &applied {
                        OrganizeMutationOutcome::Succeeded {
                            entry_id: Some(id), ..
                        } => id.clone(),
                        _ => String::new(),
                    };
                    state.receipts.insert(
                        request_id.to_owned(),
                        vec![OrganizeEntryResult {
                            entry_id: made_id,
                            outcome: applied.clone(),
                        }],
                    );
                }
                applied
            };
            self.hit_after(index);
            Ok(outcome)
        })
    }

    fn pending_receipt<'a>(
        &'a self,
        _session: &'a str,
        request_id: &'a str,
    ) -> OrganizeFuture<'a, String> {
        Box::pin(async move {
            let mut state = lock(&self.state);
            state.receipt_lookups += 1;
            if state.receipts.contains_key(request_id) {
                Ok(request_id.to_owned())
            } else {
                Err(DomainError::OperationNotFound)
            }
        })
    }

    fn reconcile_mutation<'a>(
        &'a self,
        _session: &'a str,
        receipt: &'a str,
    ) -> OrganizeFuture<'a, Vec<OrganizeEntryResult>> {
        Box::pin(async move {
            let mut state = lock(&self.state);
            state.reconciliations += 1;
            state
                .receipts
                .get(receipt)
                .cloned()
                .ok_or(DomainError::OperationNotFound)
        })
    }

    fn entry<'a>(
        &'a self,
        _session: &'a str,
        entry_id: &'a str,
    ) -> OrganizeFuture<'a, Option<OrganizeCloudEntry>> {
        Box::pin(async move {
            let index = self.next_request();
            self.hit_before(index);
            let found = {
                let mut state = lock(&self.state);
                state.heads += 1;
                if let Some(error) = state.head_error.take() {
                    return Err(error);
                }
                state.nodes.get(entry_id).map(|node| OrganizeCloudEntry {
                    entry_id: entry_id.to_owned(),
                    parent_id: node.parent.clone(),
                    name: node.name.clone(),
                    folder: node.folder,
                    created_at: node.created_at.clone(),
                })
            };
            self.hit_after(index);
            Ok(found)
        })
    }

    fn list_live<'a>(
        &'a self,
        _session: &'a str,
        parent_id: &'a str,
    ) -> OrganizeFuture<'a, Vec<OrganizeCloudEntry>> {
        Box::pin(async move {
            let index = self.next_request();
            self.hit_before(index);
            let found = {
                let mut state = lock(&self.state);
                if !state.nodes.contains_key(parent_id) {
                    return Err(DomainError::DriveNotFound);
                }
                state.lists += 1;
                state
                    .nodes
                    .iter()
                    .filter(|(_, node)| node.parent.as_deref() == Some(parent_id))
                    .map(|(id, node)| OrganizeCloudEntry {
                        entry_id: id.clone(),
                        parent_id: node.parent.clone(),
                        name: node.name.clone(),
                        folder: node.folder,
                        created_at: node.created_at.clone(),
                    })
                    .collect::<Vec<OrganizeCloudEntry>>()
            };
            self.hit_after(index);
            Ok(found)
        })
    }

    fn read_folder<'a>(&'a self, _session: &'a str, folder_id: &'a str) -> OrganizeFuture<'a, ()> {
        Box::pin(async move {
            let (path, refused) = {
                let mut reads = lock(&self.reads);
                let Some(path) = reads.path.clone() else {
                    reads.declined += 1;
                    return Err(DomainError::UnsupportedCapability);
                };
                reads.asked.push(folder_id.to_owned());
                reads.running += 1;
                reads.most_at_once = reads.most_at_once.max(reads.running);
                (path, reads.unreadable.get(folder_id).copied())
            };
            self.pass_gate().await;
            tokio::task::yield_now().await;
            if refused.is_none() {
                self.write_folder_to_index(&path, folder_id);
            }
            lock(&self.reads).running -= 1;
            refused.map_or(Ok(()), Err)
        })
    }
}

fn insert_index_row(
    path: &Path,
    id: &str,
    parent: Option<&str>,
    name: &str,
    folder: bool,
    category: &str,
    size: Option<u64>,
) {
    Connection::open(path)
        .unwrap()
        .execute(
            "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes) VALUES('a',1,?1,?2,?3,?4,?5,?6,?7)",
            params![
                id,
                parent,
                name,
                name.to_lowercase(),
                if folder { "folder" } else { "file" },
                category,
                size.map(|value| i64::try_from(value).unwrap_or(i64::MAX))
            ],
        )
        .unwrap();
}

fn cover_index_folder(path: &Path, id: &str) {
    Connection::open(path)
        .unwrap()
        .execute(
            "INSERT OR REPLACE INTO search_folder_coverage(account_scope,generation,parent_id,complete,last_reconciled_at) VALUES('a',1,?1,1,1)",
            [id],
        )
        .unwrap();
}

struct World {
    _dir: tempfile::TempDir,
    path: PathBuf,
    store: Arc<SqliteTransferStore>,
    session: Arc<SessionService>,
    sid: String,
    service: Arc<LibraryService>,
    cloud: Arc<FakeCloud>,
    drive: Option<Arc<DriveService>>,
    drive_cloud: bool,
    event_tx: UnboundedSender<OrganizeProgressEvent>,
    event_rx: UnboundedReceiver<OrganizeProgressEvent>,
    crash_rx: UnboundedReceiver<()>,
}

fn build_drive_service(session: &Arc<SessionService>, cloud: &Arc<FakeCloud>) -> Arc<DriveService> {
    let wired = [
        (LOGIN_OPERATION, AdapterKind::Fake),
        (LIST_OPERATION, AdapterKind::Fake),
        (GET_OPERATION, AdapterKind::Fake),
        (CREATE_FOLDER_OPERATION, AdapterKind::Fake),
        (RENAME_OPERATION, AdapterKind::Fake),
        (STAR_OPERATION, AdapterKind::Fake),
        (MOVE_OPERATION, AdapterKind::Fake),
        (COPY_OPERATION, AdapterKind::Fake),
        (FACET_OPERATION, AdapterKind::Fake),
    ];
    let capability = Arc::new(CapabilityService::new(session_common::CATALOG, &wired).unwrap());
    let remote: Arc<dyn DriveRemote> = Arc::new(TreeRemote {
        cloud: Arc::clone(cloud),
    });
    struct Clock;
    impl mypikpak_core::search::SearchClock for Clock {
        fn now_ms(&self) -> i64 {
            0
        }
    }
    let search = Arc::new(mypikpak_core::search::SearchService::new(
        capability.clone(),
        session.clone(),
        None,
        None,
        None,
        Arc::new(Clock),
    ));
    let remote =
        Arc::new(mypikpak_core::search::incremental::ObservedDriveRemote::new(remote, search));
    Arc::new(DriveService::new(capability, session.clone(), Some(remote)))
}

impl World {
    async fn new() -> Self {
        Self::build(false).await
    }

    async fn new_drive() -> Self {
        Self::build(true).await
    }

    async fn build(drive_cloud: bool) -> Self {
        let auth = Fixture::default();
        let session = auth.build("library-organize");
        let sid = login(&auth, &session, "a").await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lib.db");
        let store = Arc::new(SqliteTransferStore::open(&path).unwrap());
        let cloud = Arc::new(FakeCloud::new());
        let (crash_tx, crash_rx) = unbounded_channel();
        cloud.set_crash_sender(crash_tx);
        let (event_tx, event_rx) = unbounded_channel();
        let library_store: Arc<dyn LibraryStore> = store.clone();
        let service = Arc::new(LibraryService::new(session.clone(), library_store));
        let drive = if drive_cloud {
            let drive = build_drive_service(&session, &cloud);
            service.attach_organize_cloud(Arc::new(DriveCloud {
                drive: Arc::clone(&drive),
                cloud: cloud.clone(),
            }));
            Some(drive)
        } else {
            service.attach_organize_cloud(cloud.clone());
            None
        };
        let world = Self {
            _dir: dir,
            path,
            store,
            session,
            sid,
            service,
            cloud,
            drive,
            drive_cloud,
            event_tx,
            event_rx,
            crash_rx,
        };
        world.sql(
            "INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at) VALUES('a',1,'active','complete',1);
             INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category) VALUES('a',1,'root',NULL,'root','root','folder','folder');
             INSERT INTO library_roots(account_scope,root_id,content_kind,added_at) VALUES('a','root','jav',1);",
        );
        world
    }

    fn sql(&self, sql: &str) {
        Connection::open(&self.path)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }

    fn add_index(
        &self,
        id: &str,
        parent: Option<&str>,
        name: &str,
        folder: bool,
        category: &str,
        size: Option<u64>,
    ) {
        insert_index_row(&self.path, id, parent, name, folder, category, size);
    }

    fn cover(&self, id: &str) {
        cover_index_folder(&self.path, id);
    }

    /// LIB-B68: from here on the cloud can read folders into the index.
    fn allow_reads(&self) {
        lock(&self.cloud.reads).path = Some(self.path.clone());
    }

    /// A folder that index and cloud know; nobody has listed it.
    fn add_unread_folder(&self, id: &str, parent: &str, name: &str) {
        self.add_index(id, Some(parent), name, true, "folder", None);
        self.cloud
            .add_node(id, Some(parent), name, true, Some(PAST_TIME));
    }

    async fn preview(&self, picks: &[&str]) -> Result<OrganizePlanStart, DomainError> {
        let picks = picks.iter().map(|id| (*id).to_owned()).collect();
        self.service
            .organize_preview(&self.sid, picks, "dest".to_owned(), true)
            .await
    }

    fn work_state(&self, folder: &str) -> (String, bool) {
        Connection::open(&self.path)
            .unwrap()
            .query_row(
                "SELECT state,visible FROM library_works WHERE account_scope='a' AND folder_id=?1",
                [folder],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    }

    fn set_work_metadata(&self, folder: &str, title: &str) {
        Connection::open(&self.path)
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO library_works(account_scope,folder_id,root_id,state,visible,title,discovered_at,updated_at) VALUES('a',?1,'root','scraped',1,?2,1,1)",
                params![folder, title],
            )
            .unwrap();
    }

    fn plan(&self, picks: &[&str], destination: &str, all_together: bool) -> OrganizePlanStart {
        let picks: Vec<String> = picks.iter().map(|id| (*id).to_owned()).collect();
        self.service
            .organize_plan(&self.sid, &picks, destination, all_together)
            .unwrap()
    }

    async fn start(&self, plan_id: &str, selected: Option<Vec<String>>) -> String {
        self.service
            .organize_start(&self.sid, plan_id, selected, Some(self.event_tx.clone()))
            .await
            .unwrap()
    }

    async fn resume(&self) -> String {
        self.service
            .organize_resume(&self.sid, Some(self.event_tx.clone()))
            .await
            .unwrap()
    }

    async fn undo(&self) -> String {
        self.service
            .organize_undo(&self.sid, Some(self.event_tx.clone()))
            .await
            .unwrap()
    }

    async fn undo_to_end(&mut self) -> OrganizeUndoResult {
        let run_id = self.undo().await;
        assert!(!self.wait_end().await);
        let status = self.status().unwrap();
        assert_eq!(status.run.run_id, run_id);
        status.undo
    }

    fn status(&self) -> Option<OrganizeStatusView> {
        self.service.organize_status(&self.sid).unwrap()
    }

    fn restart(&mut self) {
        let concrete = Arc::new(SqliteTransferStore::open(&self.path).unwrap());
        self.store = concrete.clone();
        let library_store: Arc<dyn LibraryStore> = concrete;
        let service = Arc::new(LibraryService::new(self.session.clone(), library_store));
        if self.drive_cloud {
            let drive = build_drive_service(&self.session, &self.cloud);
            service.attach_organize_cloud(Arc::new(DriveCloud {
                cloud: self.cloud.clone(),
                drive: Arc::clone(&drive),
            }));
            self.drive = Some(drive);
        } else {
            service.attach_organize_cloud(self.cloud.clone());
            self.drive = None;
        }
        self.service = service;
        self.cloud.clear_receipts();
        self.cloud.freeze_crashes();
        self.cloud.crashed.store(false, Ordering::SeqCst);
    }

    async fn wait_end(&mut self) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let crash_rx = &mut self.crash_rx;
        let event_rx = &mut self.event_rx;
        let crashed = &self.cloud.crashed;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                panic!("organize run timed out");
            }
            tokio::select! {
                biased;
                _ = crash_rx.recv() => return true,
                event = tokio::time::timeout(remaining, event_rx.recv()) => {
                    match event {
                        Ok(Some(event)) => {
                            if matches!(
                                event.status,
                                OrganizeRunStatus::Done
                                    | OrganizeRunStatus::Stopped
                                    | OrganizeRunStatus::Undone
                            ) || (event.status == OrganizeRunStatus::Undoing
                                && event.error_code.is_some())
                            {
                                return crashed.load(Ordering::SeqCst);
                            }
                        }
                        Ok(None) => {
                            if crashed.load(Ordering::SeqCst) {
                                return true;
                            }
                            panic!("organize event stream closed");
                        }
                        Err(_) => {
                            if crashed.load(Ordering::SeqCst) {
                                return true;
                            }
                            panic!("organize run timed out");
                        }
                    }
                }
            }
        }
    }

    fn journal(&self, run_id: &str) -> Vec<OrganizeJournalEntry> {
        self.store.organize_list_entries("a", run_id).unwrap()
    }
}

async fn pair_and_own_world() -> World {
    let world = World::new().await;
    seed_pair_and_own(&world);
    world
}

async fn pair_and_own_drive_world() -> World {
    let world = World::new_drive().await;
    seed_pair_and_own(&world);
    world
}

fn seed_pair_and_own(world: &World) {
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    world.add_index(
        "unit1",
        Some("box"),
        "n0101.星降る夜の手紙.朝霧みなと",
        true,
        "folder",
        None,
    );
    world.cover("unit1");
    world.add_index(
        "v1",
        Some("box"),
        "(Tokyo-Hot)(n0101)星降る夜の手紙 朝霧みなと.wmv",
        false,
        "video",
        Some(100),
    );
    world.add_index(
        "v2",
        Some("box"),
        "n0102.別の作品.別の人.mp4",
        false,
        "video",
        Some(200),
    );
    world
        .cloud
        .add_node("root", None, "root", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("dest", Some("root"), "整理后", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("box", Some("root"), "未整理", true, Some(PAST_TIME));
    world.cloud.add_node(
        "unit1",
        Some("box"),
        "n0101.星降る夜の手紙.朝霧みなと",
        true,
        Some(PAST_TIME),
    );
    world.cloud.add_node(
        "v1",
        Some("box"),
        "(Tokyo-Hot)(n0101)星降る夜の手紙 朝霧みなと.wmv",
        false,
        Some(PAST_TIME),
    );
    world.cloud.add_node(
        "v2",
        Some("box"),
        "n0102.別の作品.別の人.mp4",
        false,
        Some(PAST_TIME),
    );
}

async fn move_only_world() -> World {
    {
        let world = World::new().await;
        world.add_index("dest", Some("root"), "整理后", true, "folder", None);
        world.cover("dest");
        world.add_index("box", Some("root"), "未整理", true, "folder", None);
        world.cover("box");
        for n in 1..=6 {
            let id = format!("u{n}");
            let name = format!("n02{n:02}.作品{n}.人{n}");
            world.add_index(&id, Some("box"), &name, true, "folder", None);
            world.cover(&id);
            world
                .cloud
                .add_node(&id, Some("box"), &name, true, Some(PAST_TIME));
        }
        world
            .cloud
            .add_node("root", None, "root", true, Some(PAST_TIME));
        world
            .cloud
            .add_node("dest", Some("root"), "整理后", true, Some(PAST_TIME));
        world
            .cloud
            .add_node("box", Some("root"), "未整理", true, Some(PAST_TIME));
        world
    }
}

#[tokio::test]
async fn lib_b34_nested_pick_dropped_and_destination_in_library_not_unit() {
    let world = World::new().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("outside", None, "外面", true, "folder", None);
    world.cover("outside");
    world.add_index("a", Some("root"), "上层", true, "folder", None);
    world.cover("a");
    world.add_index("b", Some("a"), "下层", true, "folder", None);
    world.cover("b");
    world.add_index(
        "u",
        Some("b"),
        "n0501.星降る夜の手紙.朝霧みなと",
        true,
        "folder",
        None,
    );
    world.cover("u");
    world.add_index(
        "v",
        Some("b"),
        "(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと.wmv",
        false,
        "video",
        Some(10),
    );
    // Picking b inside a drops b from the list: the group appears once.
    let plan = world.plan(&["a", "b"], "dest", true);
    assert_eq!(plan.total, 1);
    let row = &plan.page.rows[0];
    assert_eq!(row.key.number, "501");
    assert_eq!(row.decision, OrganizeDecision::Pair);

    // The destination must lie under a library root...
    let picks = vec!["a".to_owned()];
    assert_eq!(
        world
            .service
            .organize_plan(&world.sid, &picks, "outside", true),
        Err(DomainError::InvalidInput)
    );
    // ...and not inside a unit folder.
    assert_eq!(
        world.service.organize_plan(&world.sid, &picks, "u", true),
        Err(DomainError::InvalidInput)
    );
    world.add_index("inside", Some("u"), "里面", true, "folder", None);
    world.cover("inside");
    assert_eq!(
        world
            .service
            .organize_plan(&world.sid, &picks, "inside", true),
        Err(DomainError::InvalidInput)
    );
}

#[tokio::test]
async fn lib_b37_preview_reads_index_only_marks_incomplete_depth_name_taken_and_metadata() {
    let world = World::new().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    // Name already exists in the destination.
    world.add_index(
        "taken",
        Some("dest"),
        "n0301.星降る夜の手紙.朝霧みなと",
        true,
        "folder",
        None,
    );
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    // Metadata on a folder of loose videos is reported and stays.
    world.set_work_metadata("box", "旧作品名");
    // One pair group, one incomplete container, one too-deep container.
    world.add_index(
        "u1",
        Some("box"),
        "n0301.星降る夜の手紙.朝霧みなと",
        true,
        "folder",
        None,
    );
    world.add_index(
        "v1",
        Some("box"),
        "n0301.星降る夜の手紙 朝霧みなと.mp4",
        false,
        "video",
        Some(10),
    );
    world.add_index(
        "staging",
        Some("box"),
        ".n0501.wmv.mpk-abcdef123456.tmp",
        false,
        "video",
        Some(1),
    );
    world.add_index("inc", Some("box"), "未完成", true, "folder", None);
    world.add_index(
        "inc_u",
        Some("inc"),
        "n0401.別の作品.別の人",
        true,
        "folder",
        None,
    );
    world.add_index("inc_v", Some("inc"), "n0401.mp4", false, "video", Some(1));
    // Depth: box(1) -> d2(2) -> d3(3) -> d4 not opened.
    world.add_index("d2", Some("box"), "第二层", true, "folder", None);
    world.cover("d2");
    world.add_index("d3", Some("d2"), "第三层", true, "folder", None);
    world.cover("d3");
    world.add_index("d4", Some("d3"), "第四层", true, "folder", None);
    world.add_index(
        "deep_u",
        Some("d4"),
        "n0501.深い作品.人",
        true,
        "folder",
        None,
    );
    let plan = world.plan(&["box"], "dest", true);
    // No cloud call happened while planning.
    assert_eq!(world.cloud.request_count(), 0);
    assert!(
        plan.metadata_kept
            .iter()
            .any(|note| note.folder_id == "box" && note.name == "未整理")
    );
    let pair = plan
        .page
        .rows
        .iter()
        .find(|row| row.key.number == "301")
        .expect("pair row");
    assert_eq!(pair.decision, OrganizeDecision::LeftOut);
    assert_eq!(pair.reason, Some(OrganizeReason::NameTaken));
    let incomplete = plan
        .page
        .rows
        .iter()
        .find(|row| row.key.number == "401")
        .expect("incomplete row");
    assert_eq!(incomplete.reason, Some(OrganizeReason::IncompleteIndex));
    assert!(plan.notices.iter().any(|notice| notice.folder_id == "inc"
        && notice.reason == mypikpak_domain::library::OrganizeNoticeReason::IncompleteIndex));
    assert!(plan.notices.iter().any(|notice| notice.folder_id == "d4"
        && notice.reason == mypikpak_domain::library::OrganizeNoticeReason::DepthEnded));
    assert!(!plan.page.rows.iter().any(|row| row.key.number == "501"));
    assert!(
        !plan
            .page
            .rows
            .iter()
            .any(|row| row.entries.iter().any(|entry| entry.entry_id == "staging")),
        "a staging name with a number must not become a row or entry"
    );
    // Metadata row is untouched by planning.
    let title: String = Connection::open(&world.path)
        .unwrap()
        .query_row(
            "SELECT title FROM library_works WHERE folder_id='box'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(title, "旧作品名");
}

#[tokio::test]
async fn lib_b37_plan_page_returns_next_pages() {
    let world = move_only_world().await;
    // 6 move-only groups need 6 rows; plan first page keeps them all here but
    // the page call still honours cursor and limit.
    let plan = world.plan(&["box"], "dest", true);
    let page = world
        .service
        .organize_plan_page(&world.sid, &plan.plan_id, None, 2)
        .unwrap();
    assert_eq!(page.rows.len(), 2);
    assert_eq!(page.next_cursor.as_deref(), Some("2"));
    let next = world
        .service
        .organize_plan_page(&world.sid, &plan.plan_id, page.next_cursor.as_deref(), 2)
        .unwrap();
    assert_eq!(next.rows.len(), 2);
    assert_eq!(next.rows[0].key.number, "203");
    assert_eq!(
        world
            .service
            .organize_plan_page(&world.sid, &plan.plan_id, Some("nope"), 2),
        Err(DomainError::InvalidCursor)
    );
}

#[tokio::test]
async fn lib_b38_a_changed_entry_is_skipped() {
    let mut world = pair_and_own_world().await;
    let plan = world.plan(&["box"], "dest", true);
    // User renames one loose video after the preview was taken.
    world.sql("UPDATE search_index_entries SET display_name='renamed.wmv' WHERE entry_id='v2'");
    {
        let mut state = lock(&world.cloud.state);
        state.nodes.get_mut("v2").unwrap().name = "renamed.wmv".into();
    }
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    let entries = world.journal(&run_id);
    let skipped: Vec<_> = entries
        .iter()
        .filter(|entry| {
            !entry.is_folder_create && entry.outcome == OrganizeEntryOutcome::SkippedChanged
        })
        .collect();
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0].entry_id, "v2");
    assert!(
        entries
            .iter()
            .filter(|entry| entry.entry_id != "v2" && !entry.is_folder_create)
            .all(|entry| entry.outcome == OrganizeEntryOutcome::Moved)
    );
    assert!(
        !world
            .cloud
            .children_of("dest")
            .iter()
            .any(|(_, node)| node.name == "n0102.別の作品.別の人")
    );
    // The pair group still ran.
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("unit1"));
    assert_eq!(world.cloud.parent_of("unit1").as_deref(), Some("dest"));
}

#[tokio::test]
async fn lib_b38_a_user_move_gets_through() {
    let mut world = pair_and_own_drive_world().await;
    let drive = world.drive.clone().expect("drive service");
    let plan = world.plan(&["box"], "dest", true);
    let gate = world.cloud.arm_gate();
    let run_id = world.start(&plan.plan_id, None).await;
    gate.entered.await.unwrap();
    // While the organizer waits inside a light read, a user action in
    // 全部文件 goes through DriveService: the drive write gate is per call.
    let outcome = drive
        .move_entries(
            &world.sid,
            "user-req",
            vec![EntryId("v2".into())],
            Some(EntryId("dest".into())),
        )
        .await
        .unwrap();
    assert!(matches!(outcome.as_slice(), [item] if item.outcome == MutationOutcome::Succeeded));
    gate.release.send(()).unwrap();
    assert!(!world.wait_end().await);
    // The user's move changed v2 before its group ran, so that group is
    // skipped as changed and v2 stays where the user put it.
    let entries = world.journal(&run_id);
    assert!(entries.iter().any(
        |entry| entry.entry_id == "v2" && entry.outcome == OrganizeEntryOutcome::SkippedChanged
    ));
    assert_eq!(world.cloud.parent_of("v2").as_deref(), Some("dest"));
}

#[tokio::test]
async fn lib_b38_stops_after_five_failures_in_a_row() {
    let mut world = move_only_world().await;
    let plan = world.plan(&["box"], "dest", true);
    for _ in 0..5 {
        world
            .cloud
            .push_fault(Fault::Error(DomainError::NetworkFailed));
    }
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Stopped);
    assert_eq!(status.run.error_code.as_deref(), Some("too_many_failures"));
    let entries = world.journal(&run_id);
    let failed = entries
        .iter()
        .filter(|entry| entry.outcome == OrganizeEntryOutcome::Failed)
        .count();
    assert_eq!(failed, 5);
    assert!(
        entries
            .iter()
            .any(|entry| entry.outcome == OrganizeEntryOutcome::Planned)
    );
    // Continue after the failures clear.
    let run_id_resumed = world.resume().await;
    assert_eq!(run_id, run_id_resumed);
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Done);
    assert!(
        world
            .journal(&run_id)
            .iter()
            .all(|entry| entry.outcome == OrganizeEntryOutcome::Moved)
    );
}

#[tokio::test]
async fn lib_b39_refusal_stops_run_at_once_and_can_be_continued() {
    for (error, code) in [(DomainError::UploadLimitExceeded, "upload_limit_exceeded")] {
        let mut world = move_only_world().await;
        let plan = world.plan(&["box"], "dest", true);
        world.cloud.push_fault(Fault::Error(error));
        let run_id = world.start(&plan.plan_id, None).await;
        assert!(!world.wait_end().await);
        let status = world.status().unwrap();
        assert_eq!(status.run.status, OrganizeRunStatus::Stopped);
        assert_eq!(status.run.error_code.as_deref(), Some(code));
        // Stopped at once: only the one refused write was sent.
        assert_eq!(world.cloud.write_count(), 1);
        let entries = world.journal(&run_id);
        assert!(
            entries
                .iter()
                .filter(|entry| entry.outcome != OrganizeEntryOutcome::Moved)
                .all(|entry| matches!(
                    entry.outcome,
                    OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Planned
                ))
        );
        assert!(
            entries
                .iter()
                .any(|entry| entry.outcome == OrganizeEntryOutcome::Pending)
        );
        // Cleared refusal: resume finishes the same run.
        assert_eq!(world.resume().await, run_id);
        assert!(!world.wait_end().await);
        let status = world.status().unwrap();
        assert_eq!(status.run.status, OrganizeRunStatus::Done);
        assert!(
            world
                .journal(&run_id)
                .iter()
                .all(|entry| entry.outcome == OrganizeEntryOutcome::Moved)
        );
    }
}

#[tokio::test]
async fn lib_b39_unknown_answer_is_reconciled() {
    let mut world = pair_and_own_world().await;
    let plan = world.plan(&["box"], "dest", true);
    world.cloud.push_fault(Fault::UnknownCarried);
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Done);
    let entries = world.journal(&run_id);
    assert!(
        entries
            .iter()
            .all(|entry| entry.outcome == OrganizeEntryOutcome::Moved)
    );
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("unit1"));
    // Starting the same plan id again returns the same run without a request.
    let writes_before = world.cloud.write_count();
    let again = world.start(&plan.plan_id, None).await;
    assert_eq!(again, run_id);
    assert_eq!(world.cloud.write_count(), writes_before);
}

#[tokio::test]
async fn lc77_b_resolved_failed_organize_create_is_not_done() {
    let mut world = own_folder_drive_world().await;
    let plan = world.plan(&["box"], "dest", true);
    lock(&world.cloud.state).create_unknown_before_apply = true;
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Stopped);
    assert_eq!(status.run.error_code.as_deref(), Some("outcome_unknown"));
    let entries = world.journal(&run_id);
    assert!(
        entries
            .iter()
            .any(|entry| entry.is_folder_create && entry.outcome == OrganizeEntryOutcome::Unknown)
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.entry_id == "v2" && entry.outcome == OrganizeEntryOutcome::Planned)
    );
    assert_eq!(world.cloud.children_of("dest").len(), 0);

    assert_eq!(world.resume().await, run_id);
    assert!(!world.wait_end().await);
    assert_eq!(world.status().unwrap().run.status, OrganizeRunStatus::Done);
    assert_eq!(
        world
            .journal(&run_id)
            .iter()
            .find(|entry| entry.entry_id == "v2")
            .map(|entry| entry.outcome),
        Some(OrganizeEntryOutcome::Moved)
    );
}

fn assert_final_tree(world: &World) {
    assert_eq!(world.cloud.parent_of("unit1").as_deref(), Some("dest"));
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("unit1"));
    let made: Vec<_> = world
        .cloud
        .children_of("dest")
        .into_iter()
        .filter(|(_, node)| node.folder && node.name == "n0102.別の作品.別の人")
        .collect();
    assert_eq!(made.len(), 1, "exactly one made folder");
    assert_eq!(
        world.cloud.parent_of("v2"),
        made.first().map(|(id, _)| id.clone())
    );
}

#[tokio::test]
async fn lib_b39_crash_before_and_after_every_request() {
    // Count the requests of one clean run.
    let mut probe = pair_and_own_world().await;
    let probe_plan = probe.plan(&["box"], "dest", true);
    probe.start(&probe_plan.plan_id, None).await;
    assert!(!probe.wait_end().await);
    assert_final_tree(&probe);
    let total_requests = probe.cloud.request_count();
    assert!(
        total_requests >= 3,
        "requests to crash around: {total_requests}"
    );

    for index in 1..=total_requests {
        for after in [false, true] {
            let mut world = pair_and_own_world().await;
            let plan = world.plan(&["box"], "dest", true);
            if after {
                world.cloud.arm_crash_after(index);
            } else {
                world.cloud.arm_crash_before(index);
            }
            let run_id = world.start(&plan.plan_id, None).await;
            let crashed = world.wait_end().await;
            assert!(
                crashed,
                "crash {index} after={after} was reached during the run"
            );
            world.restart();
            let resumed = world.resume().await;
            assert_eq!(resumed, run_id);
            let crashed_again = world.wait_end().await;
            assert!(
                !crashed_again,
                "crash {index} after={after} resumed cleanly"
            );
            let status = world.status().unwrap();
            assert_eq!(
                status.run.status,
                OrganizeRunStatus::Done,
                "index={index} after={after}"
            );
            let entries = world.journal(&run_id);
            assert!(
                entries
                    .iter()
                    .all(|entry| entry.outcome == OrganizeEntryOutcome::Moved),
                "index={index} after={after}: {entries:?}"
            );
            assert!(
                entries
                    .iter()
                    .filter(|entry| entry.is_folder_create)
                    .all(|entry| entry.made_folder.is_some()),
                "index={index} after={after}"
            );
            assert_final_tree(&world);
        }
    }
}

async fn own_folder_world() -> World {
    let world = World::new().await;
    seed_own_folder(&world);
    world
}

async fn own_folder_drive_world() -> World {
    let world = World::new_drive().await;
    seed_own_folder(&world);
    world
}

fn seed_own_folder(world: &World) {
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    world.add_index(
        "v2",
        Some("box"),
        "n0102.別の作品.別の人.mp4",
        false,
        "video",
        Some(200),
    );
    world
        .cloud
        .add_node("root", None, "root", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("dest", Some("root"), "整理后", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("box", Some("root"), "未整理", true, Some(PAST_TIME));
    world.cloud.add_node(
        "v2",
        Some("box"),
        "n0102.別の作品.別の人.mp4",
        false,
        Some(PAST_TIME),
    );
}

async fn run_to_done(world: &mut World, picks: &[&str]) -> String {
    let plan = world.plan(picks, "dest", true);
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    run_id
}

#[tokio::test]
async fn lib_b40_undo_plain_restores_and_trashes_the_empty_made_folder() {
    let mut world = own_folder_world().await;
    run_to_done(&mut world, &["box"]).await;
    let made = world
        .cloud
        .children_of("dest")
        .into_iter()
        .find(|(_, node)| node.name == "n0102.別の作品.別の人")
        .map(|(id, _)| id)
        .expect("made folder");
    assert_eq!(world.cloud.parent_of("v2").as_deref(), Some(made.as_str()));
    let result = world.undo_to_end().await;
    assert_eq!(result.restored, 1);
    assert_eq!(result.trashed_folders, 1);
    assert!(result.left.is_empty());
    assert_eq!(world.cloud.parent_of("v2").as_deref(), Some("box"));
    assert!(world.cloud.node(&made).is_none());
    assert!(world.cloud.trashed().contains(&made));
}

#[tokio::test]
async fn lib_b40_undo_after_a_manual_move_leaves_that_entry() {
    let mut world = pair_and_own_world().await;
    run_to_done(&mut world, &["box"]).await;
    // The user moves the loose video somewhere else after the run.
    world
        .cloud
        .add_node("elsewhere", Some("root"), "别处", true, Some(PAST_TIME));
    {
        let mut state = lock(&world.cloud.state);
        state.nodes.get_mut("v1").unwrap().parent = Some("elsewhere".into());
    }
    let result = world.undo_to_end().await;
    assert_eq!(result.restored, 2);
    assert_eq!(result.left.len(), 1);
    assert_eq!(result.left[0].entry_id, "v1");
    assert_eq!(
        result.left[0].reason,
        mypikpak_domain::library::OrganizeUndoLeftReason::MovedAgain
    );
    assert_eq!(world.cloud.parent_of("unit1").as_deref(), Some("box"));
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("elsewhere"));
}

#[tokio::test]
async fn lib_b40_undo_after_a_scrape_wrote_into_the_made_folder_keeps_it() {
    let mut world = own_folder_world().await;
    run_to_done(&mut world, &["box"]).await;
    let made = world
        .cloud
        .children_of("dest")
        .into_iter()
        .find(|(_, node)| node.name == "n0102.別の作品.別の人")
        .map(|(id, _)| id)
        .expect("made folder");
    // A scrape wrote movie.nfo (or a staging file) into the made folder.
    world
        .cloud
        .add_node("nfo", Some(&made), "movie.nfo", false, Some(FUTURE_TIME));
    let result = world.undo_to_end().await;
    assert_eq!(result.restored, 1);
    assert_eq!(result.trashed_folders, 0);
    assert_eq!(result.left.len(), 1);
    assert_eq!(
        result.left[0].reason,
        mypikpak_domain::library::OrganizeUndoLeftReason::NotEmpty
    );
    assert_eq!(world.cloud.parent_of("v2").as_deref(), Some("box"));
    assert!(world.cloud.node(&made).is_some());
    assert!(!world.cloud.trashed().contains(&made));
}

#[tokio::test]
async fn lib_b40_undo_twice_changes_nothing_the_second_time() {
    let mut world = own_folder_world().await;
    let run_id = run_to_done(&mut world, &["box"]).await;
    let first = world.undo_to_end().await;
    assert_eq!(first.restored, 1);
    assert_eq!(first.trashed_folders, 1);
    let requests_before = world.cloud.request_count();
    let trash_before = world.cloud.trashed().len();
    let second_id = world.service.organize_undo(&world.sid, None).await.unwrap();
    assert_eq!(second_id, run_id);
    let second = world.status().unwrap().undo;
    assert_eq!(second.restored, 1);
    assert_eq!(second.trashed_folders, 1);
    assert!(second.left.is_empty());
    assert_eq!(world.cloud.request_count(), requests_before);
    assert_eq!(world.cloud.trashed().len(), trash_before);
}

#[tokio::test]
async fn lib_b41_metadata_warning_keeps_folder_metadata_and_ids() {
    let mut world = pair_and_own_world().await;
    world.set_work_metadata("box", "旧作品名");
    let plan = world.plan(&["box"], "dest", true);
    assert!(
        plan.metadata_kept
            .iter()
            .any(|note| note.folder_id == "box")
    );
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    // Ids of the folder and its file did not change.
    assert!(world.cloud.node("unit1").is_some());
    assert!(world.cloud.node("v1").is_some());
    let entries = world.journal(&run_id);
    assert_eq!(
        entries
            .iter()
            .find(|entry| entry.entry_id == "unit1")
            .map(|entry| entry.outcome),
        Some(OrganizeEntryOutcome::Moved)
    );
    // Metadata of the container folder of loose videos stays with it, and the
    // organizer did not rewrite library_works.
    let conn = Connection::open(&world.path).unwrap();
    let (folder, title, last_parent): (String, String, Option<String>) = conn
        .query_row(
            "SELECT folder_id,title,last_parent_id FROM library_works WHERE folder_id='box'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((folder.as_str(), title.as_str()), ("box", "旧作品名"));
    assert_eq!(last_parent, None);
}

#[tokio::test]
async fn lib_b42_plan_marks_a_mismatched_pair_unticked_and_offers_a_better_number() {
    let world = World::new().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    world.add_index(
        "u1",
        Some("box"),
        "n0501.星降る夜の手紙.朝霧みなと",
        true,
        "folder",
        None,
    );
    world.add_index(
        "u6",
        Some("box"),
        "n0600.全く別の題名.別人",
        true,
        "folder",
        None,
    );
    world.add_index(
        "v6",
        Some("box"),
        "(Tokyo-Hot)(n0600)星降る夜の手紙 朝霧みなと.wmv",
        false,
        "video",
        Some(10),
    );
    let plan = world.plan(&["box"], "dest", true);
    let row = plan
        .page
        .rows
        .iter()
        .find(|row| row.key.number == "600")
        .expect("mismatch row");
    assert_eq!(row.decision, OrganizeDecision::LeftOut);
    assert_eq!(row.reason, Some(OrganizeReason::SameNumberDifferentName));
    assert!(!row.ticked);
    assert_eq!(row.shape, Some(OrganizeDecision::Pair));
    let mismatch = row.mismatch.as_ref().expect("both names");
    assert_eq!(mismatch.unit_name, "n0600.全く別の題名.別人");
    assert_eq!(
        mismatch.loose_name,
        "(Tokyo-Hot)(n0600)星降る夜の手紙 朝霧みなと.wmv"
    );
    assert_eq!(
        mismatch.better,
        Some(mypikpak_domain::library::FamilyNumber {
            family: "tokyo_hot:N".into(),
            number: "501".into(),
        })
    );
}

#[tokio::test]
async fn lib_b43_number_decides_when_one_side_has_no_title() {
    let world = World::new().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    world.add_index("u1", Some("box"), "n0501", true, "folder", None);
    world.add_index(
        "v1",
        Some("box"),
        "(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと.wmv",
        false,
        "video",
        Some(10),
    );
    let plan = world.plan(&["box"], "dest", true);
    let row = &plan.page.rows[0];
    assert_eq!(row.decision, OrganizeDecision::Pair);
    assert!(row.ticked);
    assert!(row.mismatch.is_none());
}

#[tokio::test]
#[ignore = "perf: 5 000 organize groups plan"]
async fn lib_b37_plan_5000_groups_perf() {
    let world = World::new().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    let mut conn = Connection::open(&world.path).unwrap();
    let tx = conn.transaction().unwrap();
    {
        let mut folder = tx
            .prepare("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes) VALUES('a',1,?1,'box',?2,?2,'folder','folder',NULL)")
            .unwrap();
        let mut file = tx
            .prepare("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes) VALUES('a',1,?1,'box',?2,?2,'file','video',10)")
            .unwrap();
        let mut coverage = tx
            .prepare("INSERT INTO search_folder_coverage(account_scope,generation,parent_id,complete) VALUES('a',1,?1,1)")
            .unwrap();
        for index in 0..5_000_u32 {
            let number = 10_000 + index;
            let set = format!("n{number}.星降る夜の手紙.朝霧みなと");
            let video = format!("(Tokyo-Hot)(n{number})星降る夜の手紙 朝霧みなと.wmv");
            folder.execute(params![format!("u{number}"), set]).unwrap();
            coverage.execute([format!("u{number}")]).unwrap();
            file.execute(params![format!("v{number}"), video]).unwrap();
        }
    }
    tx.commit().unwrap();
    let started = std::time::Instant::now();
    let plan = world.plan(&["box"], "dest", true);
    let elapsed = started.elapsed();
    assert_eq!(plan.total, 5_000);
    assert!(
        elapsed <= budget(Duration::from_millis(1_500)),
        "plan took {elapsed:?}"
    );
}

async fn next_event_until(
    world: &mut World,
    predicate: impl Fn(&OrganizeProgressEvent) -> bool,
) -> OrganizeProgressEvent {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, world.event_rx.recv()).await {
            Ok(Some(event)) if predicate(&event) => return event,
            Ok(Some(_)) => continue,
            Ok(None) => panic!("organize event stream closed"),
            Err(_) => panic!("timed out waiting for an organize event"),
        }
    }
}

/// A7: a folder that could not be made keeps its files retryable; 「继续整理」
/// makes the folder and moves the files into it.
#[tokio::test]
async fn lib_b39_failed_folder_creation_retries_its_files_on_resume() {
    let mut world = own_folder_world().await;
    let plan = world.plan(&["box"], "dest", true);
    world
        .cloud
        .push_fault(Fault::Error(DomainError::NetworkFailed));
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Stopped);
    let entries = world.journal(&run_id);
    let folder_row = entries
        .iter()
        .find(|entry| entry.is_folder_create)
        .expect("folder row");
    assert_eq!(folder_row.outcome, OrganizeEntryOutcome::Failed);
    let file_row = entries
        .iter()
        .find(|entry| entry.entry_id == "v2")
        .expect("file row");
    assert_eq!(file_row.outcome, OrganizeEntryOutcome::Planned);
    assert_eq!(world.resume().await, run_id);
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Done);
    assert!(
        world
            .journal(&run_id)
            .iter()
            .all(|entry| entry.outcome == OrganizeEntryOutcome::Moved)
    );
    let made = world
        .cloud
        .children_of("dest")
        .into_iter()
        .find(|(_, node)| node.name == "n0102.別の作品.別の人")
        .map(|(id, _)| id)
        .expect("made folder");
    assert_eq!(world.cloud.parent_of("v2").as_deref(), Some(made.as_str()));
}

/// A8: an entry that is gone is 「已改变」 and does not count to the five
/// failures in a row.
#[tokio::test]
async fn lib_b38_a_gone_entry_is_changed_and_does_not_count_as_a_failure() {
    let mut world = move_only_world().await;
    let plan = world.plan(&["box"], "dest", true);
    // The first run stops at once leaving u1 pending (its request was refused).
    world
        .cloud
        .push_fault(Fault::Error(DomainError::UploadLimitExceeded));
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    assert_eq!(
        world.status().unwrap().run.status,
        OrganizeRunStatus::Stopped
    );
    // u1 vanishes before the resume; it is 「已改变」, not one of five failures.
    world.cloud.remove_node("u1");
    for _ in 0..4 {
        world
            .cloud
            .push_fault(Fault::Error(DomainError::NetworkFailed));
    }
    assert_eq!(world.resume().await, run_id);
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_ne!(status.run.error_code.as_deref(), Some("too_many_failures"));
    let entries = world.journal(&run_id);
    let gone = entries
        .iter()
        .find(|entry| entry.entry_id == "u1")
        .expect("gone row");
    assert_eq!(gone.outcome, OrganizeEntryOutcome::SkippedChanged);
    let failed = entries
        .iter()
        .filter(|entry| entry.outcome == OrganizeEntryOutcome::Failed)
        .count();
    assert_eq!(failed, 4);
    assert_eq!(
        entries
            .iter()
            .find(|entry| entry.entry_id == "u6")
            .map(|entry| entry.outcome),
        Some(OrganizeEntryOutcome::Moved),
        "the last group still ran after four failures and one changed entry"
    );
}

/// A9: an entry whose parent already is the intended one is not a journal
/// move, and undo never asks for a move to where the entry already is.
#[tokio::test]
async fn lib_b40_entries_already_in_place_are_not_moves() {
    let mut world = World::new().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "目的地", true, "folder", None);
    world.cover("box");
    world.add_index(
        "u1",
        Some("box"),
        "n0101.星降る夜の手紙.朝霧みなと",
        true,
        "folder",
        None,
    );
    world.cover("u1");
    world
        .cloud
        .add_node("root", None, "root", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("dest", Some("root"), "整理后", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("box", Some("root"), "目的地", true, Some(PAST_TIME));
    world.cloud.add_node(
        "u1",
        Some("box"),
        "n0101.星降る夜の手紙.朝霧みなと",
        true,
        Some(PAST_TIME),
    );
    let plan = world.plan(&["box"], "box", true);
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.status, OrganizeRunStatus::Done);
    assert!(
        world.journal(&run_id).is_empty(),
        "an entry already in the destination is not a move"
    );
    assert_eq!(world.cloud.write_count(), 0);
    assert_eq!(world.cloud.parent_of("u1").as_deref(), Some("box"));

    // Undo with the entry already back at its old place makes no move request.
    let mut own = own_folder_world().await;
    run_to_done(&mut own, &["box"]).await;
    own.cloud.set_node_parent("v2", "box");
    let writes_before = own.cloud.write_count();
    let result = own.undo_to_end().await;
    assert_eq!(result.restored, 1);
    assert_eq!(result.trashed_folders, 1);
    assert_eq!(
        own.cloud.write_count(),
        writes_before + 1,
        "only the empty made folder was trashed, no move was asked"
    );
    assert_eq!(own.cloud.parent_of("v2").as_deref(), Some("box"));
}

/// ORG-12(c): staging files count for the made folder's emptiness.
#[tokio::test]
async fn lib_b40_undo_keeps_a_made_folder_with_only_a_staging_file() {
    let mut world = own_folder_world().await;
    run_to_done(&mut world, &["box"]).await;
    let made = world
        .cloud
        .children_of("dest")
        .into_iter()
        .find(|(_, node)| node.name == "n0102.別の作品.別の人")
        .map(|(id, _)| id)
        .expect("made folder");
    world.cloud.add_node(
        "staging",
        Some(&made),
        ".n0102.wmv.mpk-abcdef123456.tmp",
        false,
        Some(FUTURE_TIME),
    );
    let result = world.undo_to_end().await;
    assert_eq!(result.restored, 1);
    assert_eq!(result.trashed_folders, 0);
    assert_eq!(result.left.len(), 1);
    assert_eq!(
        result.left[0].reason,
        mypikpak_domain::library::OrganizeUndoLeftReason::NotEmpty
    );
    assert!(world.cloud.node(&made).is_some());
}

/// A10: two starts of the same plan make one run, and the plan index is unique.
#[tokio::test]
async fn lib_b39_two_starts_of_one_plan_make_one_run() {
    let mut world = move_only_world().await;
    let plan = world.plan(&["box"], "dest", true);
    let service = world.service.clone();
    let sid = world.sid.clone();
    let events = world.event_tx.clone();
    let (first, second) = tokio::join!(
        service.organize_start(&sid, &plan.plan_id, None, Some(events.clone())),
        service.organize_start(&sid, &plan.plan_id, None, Some(events)),
    );
    let first = first.unwrap();
    let second = second.unwrap();
    assert_eq!(first, second);
    let runs = world.store.organize_list_runs("a").unwrap();
    assert_eq!(
        runs.iter()
            .filter(|run| run.plan_id == plan.plan_id)
            .count(),
        1
    );
    let mut duplicate = runs[0].clone();
    duplicate.run_id = "duplicate-run".into();
    assert!(
        world
            .store
            .organize_insert_run("a", &duplicate, &[])
            .is_err(),
        "the unique index rejects a second run for one plan"
    );
    assert!(!world.wait_end().await);
}

/// ORG-12(d): a new run keeps the newest finished run and every unfinished one.
#[tokio::test]
async fn lib_b39_new_run_prunes_older_finished_runs() {
    let mut world = own_folder_world().await;
    let p1 = world.plan(&["box"], "dest", true);
    let run1 = world.start(&p1.plan_id, None).await;
    assert!(!world.wait_end().await);
    let undone = world.undo_to_end().await;
    assert_eq!(undone.restored, 1);
    tokio::time::sleep(Duration::from_millis(20)).await;
    let p2 = world.plan(&["box"], "dest", true);
    let run2 = world.start(&p2.plan_id, None).await;
    assert!(!world.wait_end().await);
    tokio::time::sleep(Duration::from_millis(20)).await;
    let p3 = world.plan(&["box"], "dest", true);
    let run3 = world.start(&p3.plan_id, None).await;
    assert!(!world.wait_end().await);
    let runs = world.store.organize_list_runs("a").unwrap();
    assert!(runs.iter().all(|run| run.run_id != run1));
    assert!(runs.iter().any(|run| run.run_id == run2));
    assert!(runs.iter().any(|run| run.run_id == run3));
    assert!(
        world
            .store
            .organize_list_entries("a", &run1)
            .unwrap()
            .is_empty()
    );
}

/// A2: a stopped or failed run that moved something is undoable.
#[tokio::test]
async fn lib_b46_undo_of_a_stopped_or_failed_run_restores_its_moves() {
    for failed_status in [false, true] {
        let mut world = move_only_world().await;
        let plan = world.plan(&["box"], "dest", true);
        // First move succeeds; the second is refused at once and stops the run.
        let gate1 = world.cloud.arm_gate();
        let gate2 = world.cloud.arm_gate();
        let run_id = world.start(&plan.plan_id, None).await;
        gate1.entered.await.unwrap();
        gate1.release.send(()).unwrap();
        gate2.entered.await.unwrap();
        world
            .cloud
            .push_fault(Fault::Error(DomainError::UploadLimitExceeded));
        gate2.release.send(()).unwrap();
        assert!(!world.wait_end().await);
        let status = world.status().unwrap();
        assert_eq!(status.run.status, OrganizeRunStatus::Stopped);
        if failed_status {
            world.sql(&format!(
                "UPDATE library_organize_runs SET status='failed' WHERE run_id='{run_id}'"
            ));
        }
        let result = world.undo_to_end().await;
        assert_eq!(
            result.restored, 1,
            "LIB-B48: the refused entry never moved, so only the moved one comes back"
        );
        assert_eq!(world.cloud.parent_of("u1").as_deref(), Some("box"));
        assert_eq!(
            world.status().unwrap().run.status,
            OrganizeRunStatus::Undone
        );
    }
}

/// A1/A3/A4/B46: undo stops as `undoing` with an error code, is never picked
/// up by forward resume, returns at once and continues with 「继续撤销」.
#[tokio::test]
async fn lib_b46_undo_stops_as_undoing_resumes_and_continues() {
    let mut world = pair_and_own_world().await;
    run_to_done(&mut world, &["box"]).await;
    let gate = world.cloud.arm_gate();
    let run_id = world.undo().await;
    gate.entered.await.unwrap();
    // The command answered with the run id while undo is still open.
    let status = world.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.status, OrganizeRunStatus::Undoing);
    // A forward start or resume never runs beside an undo.
    let new_plan = world.plan(&["box"], "dest", true);
    assert_eq!(
        world
            .service
            .organize_start(&world.sid, &new_plan.plan_id, None, None)
            .await,
        Err(DomainError::UndoUnfinished)
    );
    assert_eq!(
        world.service.organize_resume(&world.sid, None).await,
        Err(DomainError::OperationNotFound)
    );
    assert_eq!(
        world.service.organize_undo(&world.sid, None).await,
        Err(DomainError::RequestConflict)
    );
    world
        .service
        .organize_stop(&world.sid, Some(&run_id))
        .unwrap();
    gate.release.send(()).unwrap();
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Undoing);
    assert_eq!(status.run.error_code.as_deref(), Some("stopped"));
    assert_eq!(status.run.run_id, run_id);
    // 「继续整理」 must not pick the undo up.
    assert_eq!(
        world.service.organize_resume(&world.sid, None).await,
        Err(DomainError::OperationNotFound)
    );
    // 「继续撤销」 continues and finishes.
    let resumed_id = world.undo().await;
    assert_eq!(resumed_id, run_id);
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Undone);
    assert!(
        world
            .journal(&run_id)
            .iter()
            .all(|entry| entry.outcome == OrganizeEntryOutcome::Undone)
    );
    assert_eq!(status.undo.restored, 3);
    assert_eq!(status.undo.trashed_folders, 1);
    assert_eq!(world.cloud.parent_of("unit1").as_deref(), Some("box"));
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("box"));
}

/// A1: a refusal during undo leaves it `undoing`; a pending undo request that
/// succeeded is undone by its location, never turned into `moved` by resume.
#[tokio::test]
async fn lib_b46_undo_refusal_stays_undo_and_pending_is_undone_not_moved() {
    let mut world = own_folder_world().await;
    run_to_done(&mut world, &["box"]).await;
    world
        .cloud
        .push_fault(Fault::Error(DomainError::UploadLimitExceeded));
    let run_id = world.undo().await;
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.status, OrganizeRunStatus::Undoing);
    assert_eq!(
        status.run.error_code.as_deref(),
        Some("upload_limit_exceeded")
    );
    assert_eq!(
        world
            .journal(&run_id)
            .iter()
            .find(|entry| entry.entry_id == "v2")
            .map(|entry| entry.outcome),
        Some(OrganizeEntryOutcome::Pending)
    );
    assert_eq!(
        world.service.organize_resume(&world.sid, None).await,
        Err(DomainError::OperationNotFound)
    );
    let resumed = world.undo().await;
    assert_eq!(resumed, run_id);
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Undone);
    assert_eq!(
        world
            .journal(&run_id)
            .iter()
            .find(|entry| entry.entry_id == "v2")
            .map(|entry| entry.outcome),
        Some(OrganizeEntryOutcome::Undone)
    );
    assert_eq!(world.cloud.parent_of("v2").as_deref(), Some("box"));
}

/// A12/B46: crash before and after every undo request; a pending move is
/// settled by where it is now.
#[tokio::test]
async fn lib_b46_crash_before_and_after_every_request() {
    let mut probe = own_folder_world().await;
    run_to_done(&mut probe, &["box"]).await;
    probe.cloud.reset_requests();
    let undone = probe.undo_to_end().await;
    assert_eq!(undone.restored, 1);
    let total_requests = probe.cloud.request_count();
    assert!(
        total_requests >= 3,
        "undo requests to crash around: {total_requests}"
    );

    for index in 1..=total_requests {
        for after in [false, true] {
            let mut world = own_folder_world().await;
            run_to_done(&mut world, &["box"]).await;
            world.cloud.reset_requests();
            if after {
                world.cloud.arm_crash_after(index);
            } else {
                world.cloud.arm_crash_before(index);
            }
            world.undo().await;
            let crashed = world.wait_end().await;
            assert!(crashed, "undo crash {index} after={after} was reached");
            world.restart();
            world.undo().await;
            let crashed_again = world.wait_end().await;
            assert!(
                !crashed_again,
                "undo crash {index} after={after} resumed cleanly"
            );
            let status = world.status().unwrap();
            assert_eq!(
                status.run.status,
                OrganizeRunStatus::Undone,
                "undo index={index} after={after}"
            );
            let entries = world.journal(&status.run.run_id);
            assert!(
                entries
                    .iter()
                    .all(|entry| entry.outcome == OrganizeEntryOutcome::Undone),
                "undo index={index} after={after}: {:?}",
                entries
            );
            assert_eq!(status.undo.restored, 1);
            assert_eq!(status.undo.trashed_folders, 1);
            assert_eq!(world.cloud.parent_of("v2").as_deref(), Some("box"));
            assert!(
                !world
                    .cloud
                    .children_of("dest")
                    .iter()
                    .any(|(_, node)| node.name == "n0102.別の作品.別の人")
            );
        }
    }
}

/// LIB-B45: a rate limit waits the named time, keeps the status time and
/// repeats the same group; a finished group resets the wait.
#[tokio::test(start_paused = true)]
async fn lib_b45_rate_limit_waits_and_repeats_the_group() {
    let mut world = pair_and_own_world().await;
    let plan = world.plan(&["box"], "dest", true);
    world
        .cloud
        .push_fault(Fault::Error(DomainError::RateLimitedFor(5_000)));
    let run_id = world.start(&plan.plan_id, None).await;
    let waiting = next_event_until(&mut world, |event| {
        event.error_code.as_deref() == Some("rate_limited")
    })
    .await;
    assert_eq!(waiting.status, OrganizeRunStatus::Running);
    let status = world.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.error_code.as_deref(), Some("rate_limited"));
    let resume_at = status.run.resume_at.expect("status says when it goes on");
    assert_eq!(resume_at - status.run.updated_at, 5_000);
    let writes = world.cloud.write_count();
    tokio::time::advance(Duration::from_millis(4_900)).await;
    tokio::task::yield_now().await;
    assert_eq!(world.cloud.write_count(), writes);
    tokio::time::advance(Duration::from_millis(100)).await;
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Done);
    assert!(
        world
            .journal(&run_id)
            .iter()
            .all(|entry| entry.outcome == OrganizeEntryOutcome::Moved)
    );
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("unit1"));
}

/// LIB-B45: default waits 60 s, 120 s, 300 s, 300 s and the fifth refusal in a
/// row stops the run.
#[tokio::test(start_paused = true)]
async fn lib_b45_four_waits_and_the_fifth_refusal_stops() {
    let mut world = pair_and_own_world().await;
    let plan = world.plan(&["box"], "dest", true);
    for _ in 0..5 {
        world
            .cloud
            .push_fault(Fault::Error(DomainError::RateLimited));
    }
    let run_id = world.start(&plan.plan_id, None).await;
    for expected_ms in [60_000_i64, 120_000, 300_000, 300_000] {
        next_event_until(&mut world, |event| {
            event.error_code.as_deref() == Some("rate_limited")
        })
        .await;
        let status = world.status().unwrap();
        assert_eq!(
            status.run.resume_at.unwrap() - status.run.updated_at,
            expected_ms
        );
        tokio::time::advance(Duration::from_millis(expected_ms as u64)).await;
    }
    let stopped = next_event_until(&mut world, |event| {
        matches!(
            event.status,
            OrganizeRunStatus::Stopped | OrganizeRunStatus::Done
        )
    })
    .await;
    assert_eq!(stopped.status, OrganizeRunStatus::Stopped);
    assert_eq!(stopped.error_code.as_deref(), Some("rate_limit_gave_up"));
    let status = world.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.status, OrganizeRunStatus::Stopped);
    assert_eq!(status.run.error_code.as_deref(), Some("rate_limit_gave_up"));
    assert_eq!(status.run.resume_at, None);
}

/// LIB-B45: a finished group resets the wait, and 停止 ends the wait at once.
#[tokio::test(start_paused = true)]
async fn lib_b45_finished_group_resets_wait_and_stop_ends_it() {
    let mut world = move_only_world().await;
    let plan = world.plan(&["box"], "dest", true);
    world
        .cloud
        .push_fault(Fault::Error(DomainError::RateLimited));
    let run_id = world.start(&plan.plan_id, None).await;
    next_event_until(&mut world, |event| {
        event.error_code.as_deref() == Some("rate_limited")
    })
    .await;
    let first = world.status().unwrap();
    assert_eq!(first.run.resume_at.unwrap() - first.run.updated_at, 60_000);
    let gate1 = world.cloud.arm_gate();
    let gate2 = world.cloud.arm_gate();
    tokio::time::advance(Duration::from_millis(60_000)).await;
    gate1.entered.await.unwrap();
    gate1.release.send(()).unwrap();
    gate2.entered.await.unwrap();
    // The next group's first move is refused; the wait starts again at 60 s.
    world
        .cloud
        .push_fault(Fault::Error(DomainError::RateLimited));
    gate2.release.send(()).unwrap();
    next_event_until(&mut world, |event| {
        event.error_code.as_deref() == Some("rate_limited")
    })
    .await;
    let second = world.status().unwrap();
    assert_eq!(
        second.run.resume_at.unwrap() - second.run.updated_at,
        60_000
    );

    // Stop ends the wait without the 60 s passing.
    let before = tokio::time::Instant::now();
    world
        .service
        .organize_stop(&world.sid, Some(&run_id))
        .unwrap();
    let stopped = next_event_until(&mut world, |event| {
        event.status == OrganizeRunStatus::Stopped
    })
    .await;
    assert_eq!(stopped.error_code.as_deref(), Some("stopped"));
    assert!(
        before.elapsed() < Duration::from_secs(1),
        "停止 ends the wait at once: {:?}",
        before.elapsed()
    );
    assert_eq!(
        world.status().unwrap().run.error_code.as_deref(),
        Some("stopped")
    );
    // With the refusal cleared, resume finishes the same run.
    assert_eq!(world.resume().await, run_id);
    assert!(!world.wait_end().await);
    assert_eq!(world.status().unwrap().run.status, OrganizeRunStatus::Done);
}

/// LIB-B45/B46: a rate limit in the middle of an undo waits and continues the
/// undo, not a forward run.
#[tokio::test(start_paused = true)]
async fn lib_b46_rate_limit_in_the_middle_of_undo_waits_and_goes_on() {
    let mut world = own_folder_world().await;
    run_to_done(&mut world, &["box"]).await;
    world
        .cloud
        .push_fault(Fault::Error(DomainError::RateLimitedFor(3_000)));
    let run_id = world.undo().await;
    next_event_until(&mut world, |event| {
        event.status == OrganizeRunStatus::Undoing
            && event.error_code.as_deref() == Some("rate_limited")
    })
    .await;
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Undoing);
    assert_eq!(status.run.resume_at.unwrap() - status.run.updated_at, 3_000);
    assert_eq!(
        world.service.organize_resume(&world.sid, None).await,
        Err(DomainError::OperationNotFound)
    );
    tokio::time::advance(Duration::from_millis(3_000)).await;
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.status, OrganizeRunStatus::Undone);
    assert_eq!(status.undo.restored, 1);
    assert_eq!(status.undo.trashed_folders, 1);
    assert_eq!(world.cloud.parent_of("v2").as_deref(), Some("box"));
}

fn tree_entry(id: &str, node: &Node) -> DriveEntry {
    let (kind, category) = if node.folder {
        (EntryKind::Folder, EntryCategory::Folder)
    } else {
        (EntryKind::File, EntryCategory::Other)
    };
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(id.to_owned()),
        name: node.name.clone(),
        kind,
        category,
        size_bytes: None,
        content_hash: None,
        modified_at: None,
        created_at: node.created_at.clone(),
        starred: false,
    }
}

fn tree_ancestors(state: &CloudState, id: &str) -> Vec<(String, String)> {
    let mut path = Vec::new();
    let mut current = state.nodes.get(id).and_then(|node| node.parent.clone());
    while let Some(parent_id) = current {
        let Some(parent) = state.nodes.get(&parent_id) else {
            break;
        };
        path.push((parent_id.clone(), parent.name.clone()));
        current = parent.parent.clone();
    }
    path.reverse();
    path
}

/// LIB-B44: a DriveRemote over the same FakeCloud tree, counting one call per
/// provider request (the detail read costs itself plus each ancestor fetch).
struct TreeRemote {
    cloud: Arc<FakeCloud>,
}

impl TreeRemote {
    fn list_page(&self, query: &DriveListQuery, live: bool) -> Result<DrivePage, DomainError> {
        const PAGE_SIZE: usize = 500;
        self.cloud.next_request();
        let mut state = lock(&self.cloud.state);
        state.list_pages += 1;
        if query.cursor.is_none() {
            state.lists += 1;
        }
        if let Some((target_page, error)) = state.list_error_at_page
            && state.list_pages == target_page
        {
            state.list_error_at_page = None;
            return Err(error);
        }
        let parent = query.parent_id.as_ref().map(|id| id.0.as_str());
        let mut items: Vec<_> = state
            .nodes
            .iter()
            .filter(|(_, node)| node.parent.as_deref() == parent)
            .filter(|(_, node)| {
                live || !mypikpak_domain::drive::is_internal_staging_name(&node.name)
            })
            .filter(|(_, node)| match query.filter_category {
                FilterCategory::All => true,
                FilterCategory::Folder => node.folder,
                FilterCategory::Video => !node.folder,
                FilterCategory::File => !node.folder,
            })
            .map(|(id, node)| tree_entry(id, node))
            .collect();
        items.sort_by(|left, right| left.id.0.cmp(&right.id.0));
        let offset: usize = match query.cursor.as_deref() {
            None => 0,
            Some(cursor) => cursor.parse().map_err(|_| DomainError::InvalidCursor)?,
        };
        let end = offset.saturating_add(PAGE_SIZE).min(items.len());
        let next_cursor = (end < items.len()).then(|| end.to_string());
        let page_items = if offset < items.len() {
            items[offset..end].to_vec()
        } else {
            Vec::new()
        };
        Ok(DrivePage {
            items: page_items,
            next_cursor,
        })
    }
}

impl DriveRemote for TreeRemote {
    fn list_directory<'a>(
        &'a self,
        _account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move { self.list_page(query, false) })
    }

    fn list_directory_live<'a>(
        &'a self,
        _account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move { self.list_page(query, true) })
    }

    fn get_entry<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async move {
            self.cloud.next_request();
            let mut state = lock(&self.cloud.state);
            state.get_entries += 1;
            if let Some(error) = state.get_entry_errors.pop_front() {
                return Err(error);
            }
            let node = state
                .nodes
                .get(&id.0)
                .cloned()
                .ok_or(DomainError::DriveNotFound)?;
            let ancestors = tree_ancestors(&state, &id.0);
            drop(state);
            for _ in 0..ancestors.len() {
                self.cloud.next_request();
            }
            let location_path = ancestors
                .into_iter()
                .map(|(id, name)| DriveAncestor {
                    id: Some(EntryId(id)),
                    name,
                })
                .collect();
            Ok(DriveEntryDetail {
                entry: tree_entry(&id.0, &node),
                location_path,
                created_at: node.created_at.clone(),
                folder_stats: None,
                add_source: None,
                source_link: None,
            })
        })
    }

    fn entry_head<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryHead> {
        Box::pin(async move {
            self.cloud.next_request();
            self.cloud.pass_gate().await;
            let state = lock(&self.cloud.state);
            let node = state.nodes.get(&id.0).ok_or(DomainError::DriveNotFound)?;
            Ok(DriveEntryHead {
                id: EntryId(id.0.clone()),
                parent_id: node.parent.clone().map(EntryId),
                name: node.name.clone(),
                kind: if node.folder {
                    EntryKind::Folder
                } else {
                    EntryKind::File
                },
            })
        })
    }

    fn create_folder<'a>(
        &'a self,
        _account: &'a AccountScope,
        parent: Option<&'a EntryId>,
        name: &'a str,
    ) -> DriveFuture<'a, FolderCreateOutcome> {
        Box::pin(async move {
            self.cloud.next_request();
            self.cloud.note_write();
            let unknown = std::mem::take(&mut lock(&self.cloud.state).create_unknown_before_apply);
            if unknown {
                return Err(DomainError::MutationUnknown);
            }
            let parent = parent
                .map(|id| id.0.clone())
                .unwrap_or_else(|| "root".to_owned());
            let outcome = {
                let mut state = lock(&self.cloud.state);
                FakeCloud::apply_create(&mut state, &parent, name)
            };
            match outcome {
                OrganizeMutationOutcome::Succeeded {
                    entry_id: Some(id), ..
                } => {
                    let state = lock(&self.cloud.state);
                    let node = state
                        .nodes
                        .get(&id)
                        .ok_or(DomainError::DriveInvalidResponse)?;
                    Ok(FolderCreateOutcome::Created(tree_entry(&id, node)))
                }
                _ => Ok(FolderCreateOutcome::NameConflict {
                    suggested_name: name.to_owned(),
                }),
            }
        })
    }

    fn rename_entry<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
        name: &'a str,
    ) -> DriveFuture<'a, mypikpak_domain::drive::RenameOutcome> {
        Box::pin(async move {
            self.cloud.next_request();
            self.cloud.note_write();
            let mut state = lock(&self.cloud.state);
            let node = state
                .nodes
                .get_mut(&id.0)
                .ok_or(DomainError::DriveNotFound)?;
            node.name = name.to_owned();
            Ok(mypikpak_domain::drive::RenameOutcome::Renamed(tree_entry(
                &id.0, node,
            )))
        })
    }

    fn move_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.cloud.next_request();
            self.cloud.note_write();
            let target = target.map(|id| id.0.clone()).unwrap_or_default();
            let mut state = lock(&self.cloud.state);
            let unknown_after_apply = std::mem::take(&mut state.move_apply_then_unknown);
            let mut results = Vec::new();
            for id in ids {
                let name = state
                    .nodes
                    .get(&id.0)
                    .map(|node| node.name.clone())
                    .unwrap_or_default();
                let applied = FakeCloud::apply_move(&mut state, &id.0, &target);
                results.push(BatchItemResult {
                    entry_id: id.clone(),
                    name,
                    outcome: match applied {
                        OrganizeMutationOutcome::Succeeded { .. } => MutationOutcome::Succeeded,
                        OrganizeMutationOutcome::Failed => MutationOutcome::Failed,
                        OrganizeMutationOutcome::Unknown => MutationOutcome::Unknown,
                    },
                    final_name: None,
                    code: None,
                    receipt: None,
                });
            }
            if unknown_after_apply {
                return Err(DomainError::MutationUnknown);
            }
            Ok(results)
        })
    }
}

fn drive_entry_result(item: BatchItemResult) -> OrganizeEntryResult {
    let outcome = match item.outcome {
        MutationOutcome::Succeeded => OrganizeMutationOutcome::Succeeded {
            entry_id: Some(item.entry_id.0.clone()),
            final_name: item.final_name.clone(),
        },
        MutationOutcome::Failed => OrganizeMutationOutcome::Failed,
        MutationOutcome::Unknown => OrganizeMutationOutcome::Unknown,
    };
    OrganizeEntryResult {
        entry_id: item.entry_id.0,
        outcome,
    }
}

fn drive_entry_head(entry: &OrganizeCloudEntry) -> DriveEntryHead {
    DriveEntryHead {
        id: EntryId(entry.entry_id.clone()),
        parent_id: entry.parent_id.clone().map(EntryId),
        name: entry.name.clone(),
        kind: if entry.folder {
            EntryKind::Folder
        } else {
            EntryKind::File
        },
    }
}

struct DriveCloud {
    drive: Arc<DriveService>,
    cloud: Arc<FakeCloud>,
}

impl OrganizeCloud for DriveCloud {
    fn user_write_version(&self) -> Option<u64> {
        Some(self.drive.user_write_version())
    }

    fn create_folder<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        parent: &'a str,
        name: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            match self
                .drive
                .create_folder(
                    session,
                    request_id,
                    Some(EntryId(parent.to_owned())),
                    name.to_owned(),
                )
                .await
            {
                Ok(FolderCreateOutcome::Created(entry)) => Ok(OrganizeMutationOutcome::Succeeded {
                    entry_id: Some(entry.id.0),
                    final_name: Some(entry.name),
                }),
                Ok(FolderCreateOutcome::NameConflict { .. }) => Ok(OrganizeMutationOutcome::Failed),
                Err(DomainError::MutationUnknown) => Ok(OrganizeMutationOutcome::Unknown),
                Err(error) => Err(error),
            }
        })
    }

    fn rename_folder<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        id: &'a str,
        name: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            match self
                .drive
                .rename_organize_folder(
                    session,
                    request_id,
                    EntryId(id.to_owned()),
                    name.to_owned(),
                )
                .await
            {
                Ok(mypikpak_domain::drive::RenameOutcome::Renamed(entry)) => {
                    Ok(OrganizeMutationOutcome::Succeeded {
                        entry_id: Some(entry.id.0),
                        final_name: Some(entry.name),
                    })
                }
                Ok(mypikpak_domain::drive::RenameOutcome::NameConflict { .. }) => {
                    Ok(OrganizeMutationOutcome::Failed)
                }
                Err(error) => Err(error),
            }
        })
    }

    fn move_entries<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        entries: &'a [OrganizeCloudEntry],
        target: &'a str,
        target_head: Option<&'a OrganizeCloudEntry>,
        user_write_version: Option<u64>,
    ) -> OrganizeFuture<'a, Vec<OrganizeEntryResult>> {
        Box::pin(async move {
            let ids: Vec<EntryId> = entries
                .iter()
                .map(|entry| EntryId(entry.entry_id.clone()))
                .collect();
            let hints = MoveHints {
                user_write_version,
                captures: entries.iter().map(drive_entry_head).collect(),
                target_head: target_head.map(drive_entry_head),
            };
            match self
                .drive
                .move_entries_with_hints(
                    session,
                    request_id,
                    ids,
                    Some(EntryId(target.to_owned())),
                    hints,
                )
                .await
            {
                Ok(results) => {
                    if let Some(error) = batch_rate_limit(&results) {
                        return Err(error);
                    }
                    Ok(results.into_iter().map(drive_entry_result).collect())
                }
                Err(DomainError::MutationUnknown) => Ok(entries
                    .iter()
                    .map(|entry| OrganizeEntryResult {
                        entry_id: entry.entry_id.clone(),
                        outcome: OrganizeMutationOutcome::Unknown,
                    })
                    .collect()),
                Err(error) => Err(error),
            }
        })
    }

    fn trash_entry<'a>(
        &'a self,
        _session: &'a str,
        _request_id: &'a str,
        entry_id: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            self.cloud.next_request();
            self.cloud.note_write();
            Ok(FakeCloud::apply_trash(
                &mut lock(&self.cloud.state),
                entry_id,
            ))
        })
    }

    fn pending_receipt<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
    ) -> OrganizeFuture<'a, String> {
        Box::pin(async move {
            self.drive
                .pending_receipt(session, request_id)
                .await
                .map(|receipt| receipt.0)
        })
    }

    fn reconcile_mutation<'a>(
        &'a self,
        session: &'a str,
        receipt: &'a str,
    ) -> OrganizeFuture<'a, Vec<OrganizeEntryResult>> {
        Box::pin(async move {
            let outcome = self
                .drive
                .reconcile_mutation(
                    session,
                    &mypikpak_domain::drive::MutationReceiptId(receipt.to_owned()),
                )
                .await?;
            let results = match outcome {
                ReconcileOutcome::Resolved { results }
                | ReconcileOutcome::Unresolved { results } => results,
            };
            if let Some(error) = batch_rate_limit(&results) {
                return Err(error);
            }
            Ok(results.into_iter().map(drive_entry_result).collect())
        })
    }

    fn entry<'a>(
        &'a self,
        session: &'a str,
        entry_id: &'a str,
    ) -> OrganizeFuture<'a, Option<OrganizeCloudEntry>> {
        Box::pin(async move {
            match self
                .drive
                .entry_head(session, &EntryId(entry_id.to_owned()))
                .await
            {
                Ok(head) => Ok(Some(OrganizeCloudEntry {
                    entry_id: head.id.0,
                    parent_id: head.parent_id.map(|id| id.0),
                    name: head.name,
                    folder: head.kind == EntryKind::Folder,
                    created_at: None,
                })),
                Err(DomainError::DriveNotFound) => Ok(None),
                Err(error) => Err(error),
            }
        })
    }

    fn list_live<'a>(
        &'a self,
        session: &'a str,
        parent_id: &'a str,
    ) -> OrganizeFuture<'a, Vec<OrganizeCloudEntry>> {
        Box::pin(async move {
            let mut entries = Vec::new();
            let mut cursor = None;
            loop {
                let page = self
                    .drive
                    .list_directory_raw(
                        session,
                        DriveListQuery {
                            parent_id: Some(EntryId(parent_id.to_owned())),
                            cursor,
                            ..Default::default()
                        },
                    )
                    .await?;
                entries.extend(page.items.into_iter().map(|item| OrganizeCloudEntry {
                    entry_id: item.id.0,
                    parent_id: Some(parent_id.to_owned()),
                    name: item.name,
                    folder: item.kind == EntryKind::Folder,
                    created_at: item.created_at,
                }));
                cursor = page.next_cursor;
                if cursor.is_none() {
                    return Ok(entries);
                }
            }
        })
    }
}

/// LIB-B44: counts the remote calls of a pair group and of an own folder group.
#[tokio::test]
async fn lib_b44_requests_of_a_group() {
    let mut world = pair_and_own_drive_world().await;
    let plan = world.plan(&["box"], "dest", true);
    world.cloud.reset_requests();
    world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    let pair_requests = world.cloud.request_count();
    assert!(
        pair_requests <= 14,
        "pair + own groups used {pair_requests} remote calls"
    );
    assert_eq!(
        world.cloud.list_count(),
        0,
        "the destination is not listed when no folder request is unknown"
    );
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("unit1"));
    assert_eq!(world.cloud.parent_of("unit1").as_deref(), Some("dest"));
    assert_final_tree(&world);

    let mut own = own_folder_drive_world().await;
    let plan = own.plan(&["box"], "dest", true);
    own.cloud.reset_requests();
    own.start(&plan.plan_id, None).await;
    assert!(!own.wait_end().await);
    let own_requests = own.cloud.request_count();
    assert!(
        own_requests <= 14,
        "an own folder group used {own_requests} remote calls"
    );
    assert_eq!(
        own.cloud.list_count(),
        0,
        "a fresh own-folder group lists no destination"
    );
    let made = own
        .cloud
        .children_of("dest")
        .into_iter()
        .find(|(_, node)| node.name == "n0102.別の作品.別の人")
        .map(|(id, _)| id)
        .expect("made folder");
    assert_eq!(own.cloud.parent_of("v2").as_deref(), Some(made.as_str()));
}

struct SubtitleTestSource {
    found: Arc<Notify>,
}

impl SubtitleSourcePort for SubtitleTestSource {
    fn find<'a>(&'a self, _: SubtitleQuery<'a>) -> LibraryFuture<'a, Option<PickedSubtitle>> {
        Box::pin(async move {
            self.found.notify_one();
            Ok(Some(PickedSubtitle {
                source: "xunlei".into(),
                lang: "zh-Hans".into(),
                ext: "srt".into(),
                bytes: b"1\n".to_vec(),
            }))
        })
    }
}

struct SubtitleTestCloud {
    formal: Arc<Mutex<Option<String>>>,
    listed: Arc<AtomicUsize>,
}

impl CloudWritePort for SubtitleTestCloud {
    fn list<'a>(&'a self, _: &'a str, _: &'a str) -> LibraryFuture<'a, Vec<CloudEntry>> {
        self.listed.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(Vec::new()) })
    }
    fn create_folder<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: &'a str,
    ) -> LibraryFuture<'a, String> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn move_video<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn enqueue<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a str>,
        _: &'a str,
        _: SourceGrantId,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn upload_outcome<'a>(&'a self, _: &'a str, _: &'a str) -> LibraryFuture<'a, UploadOutcome> {
        let final_name = self.formal.lock().unwrap().clone().unwrap_or_default();
        Box::pin(async move {
            Ok(UploadOutcome::Completed {
                entry_id: "sub-1".into(),
                final_name,
            })
        })
    }
    fn trash<'a>(&'a self, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn rename<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

struct SubtitleTestStaging {
    entered: Arc<Notify>,
    release: Arc<Notify>,
    formal: Arc<Mutex<Option<String>>>,
}

impl StagingPort for SubtitleTestStaging {
    fn stage<'a>(&'a self, _: &'a str, _: Vec<u8>) -> LibraryFuture<'a, String> {
        Box::pin(async move {
            self.entered.notify_one();
            self.release.notified().await;
            Ok("a".repeat(40))
        })
    }
    fn grant<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        formal_name: &'a str,
        _: &'a str,
    ) -> LibraryFuture<'a, SourceGrantId> {
        *self.formal.lock().unwrap() = Some(formal_name.to_owned());
        Box::pin(async { Ok(SourceGrantId("grant".into())) })
    }
    fn discard<'a>(&'a self, _: &'a str) -> LibraryFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

/// ORG-7/LIB-B38: a subtitle upload waits for at most one organizer group.
#[tokio::test]
async fn lib_b38_a_scrape_write_waits_for_one_group() {
    let mut world = move_only_world().await;
    world.add_index("w1", Some("root"), "w1", true, "folder", None);
    world.cover("w1");
    world.add_index(
        "w1-v",
        Some("w1"),
        "SSIS-001.mp4",
        false,
        "video",
        Some(1_000),
    );
    world.sql(
        "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,runtime_min,discovered_at,updated_at) \
         VALUES('a','w1','root','scraped',1,'SSIS-001',120,1,1)",
    );
    world
        .service
        .subtitle_enqueue(&world.sid, &["w1".to_owned()])
        .unwrap();
    let found = Arc::new(Notify::new());
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let formal = Arc::new(Mutex::new(None));
    let listed = Arc::new(AtomicUsize::new(0));
    let plan = world.plan(&["box"], "dest", true);
    let gate1 = world.cloud.arm_gate();
    let gate2 = world.cloud.arm_gate();
    let _run_id = world.start(&plan.plan_id, None).await;
    gate1.entered.await.unwrap();
    let _handle = world
        .service
        .subtitle_start(
            &world.sid,
            SubtitlePorts {
                sources: Arc::new(SubtitleTestSource {
                    found: Arc::clone(&found),
                }),
                cloud: Arc::new(SubtitleTestCloud {
                    formal: Arc::clone(&formal),
                    listed: Arc::clone(&listed),
                }),
                staging: Arc::new(SubtitleTestStaging {
                    entered: Arc::clone(&entered),
                    release: Arc::clone(&release),
                    formal: Arc::clone(&formal),
                }),
                events: tokio::sync::mpsc::unbounded_channel().0,
            },
        )
        .unwrap();
    found.notified().await;
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    // The organizer holds the library write lock for group 1, so the subtitle
    // upload has done only its first listing and cannot reach staging yet.
    assert_eq!(
        listed.load(Ordering::SeqCst),
        1,
        "the subtitle upload must wait for the organizer group"
    );
    gate1.release.send(()).unwrap();
    // Between two groups the lock is free: the subtitle upload gets in.
    tokio::time::timeout(Duration::from_secs(2), entered.notified())
        .await
        .expect("the subtitle upload gets in between groups");
    release.notify_one();
    gate2.entered.await.unwrap();
    gate2.release.send(()).unwrap();
    assert!(!world.wait_end().await);
}

/// ORG-11: a nested library root inside a picked container is a container even
/// when its name looks like a unit code.
#[tokio::test]
async fn lib_b35_nested_library_root_is_a_container() {
    let world = World::new().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    world.add_index("nested", Some("box"), "n0901.作品.人", true, "folder", None);
    world.cover("nested");
    world.sql(
        "INSERT INTO library_roots(account_scope,root_id,content_kind,added_at) VALUES('a','nested','jav',1)",
    );
    world.add_index("v", Some("nested"), "n0902.mp4", false, "video", Some(10));
    let plan = world.plan(&["box"], "dest", true);
    assert!(!plan.page.rows.iter().any(|row| row.key.number == "901"));
    let row = plan
        .page
        .rows
        .iter()
        .find(|row| row.key.number == "902")
        .expect("the nested root is opened, not treated as a unit");
    assert_eq!(row.decision, OrganizeDecision::OwnFolder);
}

async fn pair_world() -> World {
    let world = World::new().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    world.add_index(
        "unit1",
        Some("box"),
        "n0101.星降る夜の手紙.朝霧みなと",
        true,
        "folder",
        None,
    );
    world.cover("unit1");
    world.add_index(
        "v1",
        Some("box"),
        "(Tokyo-Hot)(n0101)星降る夜の手紙 朝霧みなと.wmv",
        false,
        "video",
        Some(100),
    );
    world
        .cloud
        .add_node("root", None, "root", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("dest", Some("root"), "整理后", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("box", Some("root"), "未整理", true, Some(PAST_TIME));
    world.cloud.add_node(
        "unit1",
        Some("box"),
        "n0101.星降る夜の手紙.朝霧みなと",
        true,
        Some(PAST_TIME),
    );
    world.cloud.add_node(
        "v1",
        Some("box"),
        "(Tokyo-Hot)(n0101)星降る夜の手紙 朝霧みなと.wmv",
        false,
        Some(PAST_TIME),
    );
    world
}

async fn batched_own_world() -> World {
    let world = World::new().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    world.add_index(
        "v2",
        Some("box"),
        "(Tokyo-Hot)(n0102)別の作品 別の人.wmv",
        false,
        "video",
        Some(200),
    );
    world.add_index("p2", Some("box"), "n0102.jpg", false, "image", Some(10));
    world
        .cloud
        .add_node("root", None, "root", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("dest", Some("root"), "整理后", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("box", Some("root"), "未整理", true, Some(PAST_TIME));
    world.cloud.add_node(
        "v2",
        Some("box"),
        "(Tokyo-Hot)(n0102)別の作品 別の人.wmv",
        false,
        Some(PAST_TIME),
    );
    world
        .cloud
        .add_node("p2", Some("box"), "n0102.jpg", false, Some(PAST_TIME));
    world
}

/// LIB-B38 (made exact): an entry moved by the user into the target folder
/// before its group runs is 「已改变」, and undo asks for nothing.
#[tokio::test]
async fn lib_b38_user_move_into_the_intended_target_is_changed() {
    let mut world = pair_world().await;
    let plan = world.plan(&["box"], "dest", true);
    world.cloud.set_node_parent("v1", "unit1");
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    let entries = world.journal(&run_id);
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.entry_id.as_str())
            .collect::<std::collections::BTreeSet<_>>(),
        ["unit1", "v1"].into_iter().collect()
    );
    assert!(
        entries
            .iter()
            .all(|entry| entry.outcome == OrganizeEntryOutcome::SkippedChanged),
        "{entries:?}"
    );
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("unit1"));
    assert_eq!(world.cloud.parent_of("unit1").as_deref(), Some("box"));
    world.cloud.reset_requests();
    let result = world.undo_to_end().await;
    assert_eq!(result.restored, 0);
    assert_eq!(result.trashed_folders, 0);
    assert_eq!(world.cloud.request_count(), 0);
    assert_eq!(
        world.status().unwrap().run.status,
        OrganizeRunStatus::Undone
    );
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("unit1"));
}

/// LIB-B47: a taken name is final for the group; a folder of the user is
/// never adopted and the run goes on to Done.
#[tokio::test]
async fn lib_b47_name_taken_is_final_and_does_not_adopt_the_users_folder() {
    let mut world = own_folder_world().await;
    let plan = world.plan(&["box"], "dest", true);
    let gate = world.cloud.arm_gate();
    let run_id = world.start(&plan.plan_id, None).await;
    gate.entered.await.unwrap();
    world.cloud.add_node(
        "user-made",
        Some("dest"),
        "n0102.別の作品.別の人",
        true,
        Some(FUTURE_TIME),
    );
    gate.release.send(()).unwrap();
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.status, OrganizeRunStatus::Done);
    let entries = world.journal(&run_id);
    assert!(
        entries
            .iter()
            .all(|entry| entry.outcome == OrganizeEntryOutcome::Left),
        "{entries:?}"
    );
    assert_eq!(world.cloud.parent_of("v2").as_deref(), Some("box"));
    assert!(world.cloud.children_of("user-made").is_empty());
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().any(|entry| entry.entry_id == "v2"));
    let made = entries.iter().find(|entry| entry.is_folder_create).unwrap();
    assert_eq!(
        world.cloud.trashed(),
        vec![made.made_folder.clone().unwrap()]
    );
    assert!(
        entries
            .iter()
            .all(|entry| entry.left_reason.as_deref() == Some("name_taken"))
    );
    assert_eq!(status.issues.len(), 1);
    assert_eq!(status.issues[0].outcome, OrganizeIssueOutcome::Skipped);
    assert_eq!(status.issues[0].reason, "name_taken");
}

/// LIB-B47: a missing destination is final, stops the run with that code,
/// and undo of a run that moved nothing ends it as Undone.
#[tokio::test]
async fn lib_b47_missing_destination_stops_the_run_and_undo_of_nothing_is_undone() {
    let mut own = own_folder_world().await;
    let plan = own.plan(&["box"], "dest", true);
    own.cloud.remove_node("dest");
    let run_id = own.start(&plan.plan_id, None).await;
    assert!(!own.wait_end().await);
    let status = own.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.status, OrganizeRunStatus::Stopped);
    assert_eq!(
        status.run.error_code.as_deref(),
        Some("destination_missing")
    );
    let entries = own.journal(&run_id);
    assert!(
        entries
            .iter()
            .all(|entry| entry.outcome == OrganizeEntryOutcome::Left
                && entry.left_reason.as_deref() == Some("destination_missing"))
    );
    own.cloud.reset_requests();
    let undone = own.undo_to_end().await;
    assert_eq!(undone.restored, 0);
    assert_eq!(undone.trashed_folders, 0);
    assert_eq!(own.cloud.request_count(), 0);
    assert_eq!(own.status().unwrap().run.status, OrganizeRunStatus::Undone);
    assert_eq!(own.cloud.parent_of("v2").as_deref(), Some("box"));

    let mut moved = move_only_world().await;
    let plan = moved.plan(&["box"], "dest", true);
    moved.cloud.remove_node("dest");
    let run_id = moved.start(&plan.plan_id, None).await;
    assert!(!moved.wait_end().await);
    let status = moved.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.status, OrganizeRunStatus::Stopped);
    assert_eq!(
        status.run.error_code.as_deref(),
        Some("destination_missing")
    );
    moved.cloud.reset_requests();
    let undone = moved.undo_to_end().await;
    assert_eq!(undone.restored, 0);
    assert_eq!(undone.trashed_folders, 0);
    assert_eq!(moved.cloud.request_count(), 0);
    assert_eq!(
        moved.status().unwrap().run.status,
        OrganizeRunStatus::Undone
    );
}

/// ORG2-3: a Pending move is reconciled before the changed group is skipped;
/// the in-flight entry stays Moved and can be undone.
#[tokio::test]
async fn lib_b38_a_pending_move_is_reconciled_before_a_changed_group_is_skipped() {
    let mut world = pair_world().await;
    let plan = world.plan(&["box"], "dest", true);
    let gate = world.cloud.arm_gate();
    let run_id = world.start(&plan.plan_id, None).await;
    gate.entered.await.unwrap();
    let index = world.cloud.request_count();
    world.cloud.arm_crash_after(index);
    gate.release.send(()).unwrap();
    assert!(world.wait_end().await);
    let entries = world.journal(&run_id);
    let pending = entries
        .iter()
        .find(|entry| entry.entry_id == "v1")
        .expect("video row");
    assert_eq!(pending.outcome, OrganizeEntryOutcome::Pending);
    assert!(pending.request_id.is_some());
    {
        let mut state = lock(&world.cloud.state);
        state.nodes.get_mut("unit1").unwrap().name = "renamed-set".into();
    }
    world.restart();
    assert_eq!(world.resume().await, run_id);
    assert!(!world.wait_end().await);
    let entries = world.journal(&run_id);
    assert_eq!(
        entries
            .iter()
            .find(|entry| entry.entry_id == "v1")
            .map(|entry| entry.outcome),
        Some(OrganizeEntryOutcome::Moved)
    );
    assert_eq!(
        entries
            .iter()
            .find(|entry| entry.entry_id == "unit1")
            .map(|entry| entry.outcome),
        Some(OrganizeEntryOutcome::SkippedChanged)
    );
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("unit1"));
    let result = world.undo_to_end().await;
    assert_eq!(result.restored, 1);
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("box"));
}

/// LIB-B44: 1 video + 800 loose pictures lists the parent once, reads the
/// target once, and moves in batches of up to 100 ids: at most 60 requests.
#[tokio::test]
async fn lib_b44_one_video_and_800_pictures_use_one_list_and_batched_moves() {
    let mut world = World::new_drive().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    let video = "(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと.wmv";
    world.add_index("v", Some("box"), video, false, "video", Some(1_000));
    {
        let mut conn = Connection::open(&world.path).unwrap();
        let tx = conn.transaction().unwrap();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes) VALUES('a',1,?1,'box','n0501.jpg','n0501.jpg','file','image',10)",
                )
                .unwrap();
            for i in 0..800_u32 {
                stmt.execute([format!("p{i}")]).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    {
        let mut state = lock(&world.cloud.state);
        state.nodes.insert(
            "root".into(),
            Node {
                parent: None,
                name: "root".into(),
                folder: true,
                created_at: Some(PAST_TIME.into()),
            },
        );
        state.nodes.insert(
            "dest".into(),
            Node {
                parent: Some("root".into()),
                name: "整理后".into(),
                folder: true,
                created_at: Some(PAST_TIME.into()),
            },
        );
        state.nodes.insert(
            "box".into(),
            Node {
                parent: Some("root".into()),
                name: "未整理".into(),
                folder: true,
                created_at: Some(PAST_TIME.into()),
            },
        );
        state.nodes.insert(
            "v".into(),
            Node {
                parent: Some("box".into()),
                name: video.into(),
                folder: false,
                created_at: Some(PAST_TIME.into()),
            },
        );
        for i in 0..800_u32 {
            state.nodes.insert(
                format!("p{i}"),
                Node {
                    parent: Some("box".into()),
                    name: "n0501.jpg".into(),
                    folder: false,
                    created_at: Some(PAST_TIME.into()),
                },
            );
        }
    }
    let plan = world.plan(&["box"], "dest", true);
    assert_eq!(plan.ready, 1);
    world.cloud.reset_requests();
    let run_id = world.start(&plan.plan_id, None).await;
    let forward_done =
        next_event_until(&mut world, |event| event.status == OrganizeRunStatus::Done).await;
    assert_eq!(forward_done.total, 1);
    assert_eq!(forward_done.done, 1);
    assert_eq!(forward_done.moved, 1);
    assert_eq!(forward_done.skipped, 0);
    assert_eq!(forward_done.failed, 0);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Done);
    assert_eq!(
        status.counts,
        OrganizeRunCounts {
            total: 1,
            done: 1,
            moved: 1,
            skipped: 0,
            failed: 0,
        }
    );
    assert!(status.can_undo);
    assert!(
        world.cloud.request_count() <= 60,
        "1 + 800 group used {} requests",
        world.cloud.request_count()
    );
    assert_eq!(world.cloud.list_count(), 1);
    assert_eq!(world.cloud.list_page_count(), 2);
    let entries = world.journal(&run_id);
    let mut counts: HashMap<String, usize> = HashMap::new();
    for entry in entries.iter().filter(|entry| !entry.is_folder_create) {
        let request_id = entry.request_id.clone().expect("request id");
        *counts.entry(request_id).or_default() += 1;
    }
    assert_eq!(counts.len(), 9, "801 files move in 9 requests of up to 100");
    assert!(counts.values().all(|count| *count <= 100));
    let made = world
        .cloud
        .children_of("dest")
        .into_iter()
        .find(|(_, node)| node.name == "(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと")
        .map(|(id, _)| id)
        .expect("made folder");
    assert_eq!(world.cloud.parent_of("v").as_deref(), Some(made.as_str()));
    assert_eq!(world.cloud.parent_of("p0").as_deref(), Some(made.as_str()));
    assert_eq!(
        world.cloud.parent_of("p799").as_deref(),
        Some(made.as_str())
    );
    world.cloud.reset_requests();
    world.undo().await;
    let undo_done = next_event_until(&mut world, |event| {
        event.status == OrganizeRunStatus::Undone
    })
    .await;
    assert_eq!(undo_done.total, 1);
    assert_eq!(undo_done.done, 1);
    assert_eq!(undo_done.failed, 0);
    let undo_status = world.status().unwrap();
    assert_eq!(
        undo_status.counts,
        OrganizeRunCounts {
            total: 1,
            done: 1,
            moved: 0,
            skipped: 0,
            failed: 0,
        }
    );
    assert!(!undo_status.can_undo);
    let undo = undo_status.undo;
    assert_eq!(undo.restored, 801);
    assert_eq!(undo.trashed_folders, 1);
    assert!(world.cloud.request_count() <= 60);
    assert_eq!(world.cloud.list_count(), 2);
    assert_eq!(world.cloud.list_page_count(), 3);
    assert_eq!(world.cloud.children_of("box").len(), 801);
}

/// LIB-B44: crash sweeps around a batched move, including a partial batch
/// where some ids moved and some did not.
#[tokio::test]
async fn lib_b44_batched_move_crash_sweep_some_ids_moved_some_not() {
    let mut probe = batched_own_world().await;
    let plan = probe.plan(&["box"], "dest", true);
    probe.start(&plan.plan_id, None).await;
    assert!(!probe.wait_end().await);
    let total_requests = probe.cloud.request_count();
    assert!(total_requests >= 3);
    for index in 1..=total_requests {
        for after in [false, true] {
            let mut world = batched_own_world().await;
            let plan = world.plan(&["box"], "dest", true);
            if after {
                world.cloud.arm_crash_after(index);
            } else {
                world.cloud.arm_crash_before(index);
            }
            let run_id = world.start(&plan.plan_id, None).await;
            let crashed = world.wait_end().await;
            assert!(crashed, "batched crash {index} after={after} was reached");
            world.restart();
            assert_eq!(world.resume().await, run_id);
            assert!(
                !world.wait_end().await,
                "batched crash {index} after={after} resumed cleanly"
            );
            let status = world.status().unwrap();
            assert_eq!(
                status.run.status,
                OrganizeRunStatus::Done,
                "index={index} after={after}"
            );
            let entries = world.journal(&run_id);
            assert!(
                entries
                    .iter()
                    .all(|entry| entry.outcome == OrganizeEntryOutcome::Moved),
                "index={index} after={after}: {entries:?}"
            );
            let made = world
                .cloud
                .children_of("dest")
                .into_iter()
                .find(|(_, node)| node.name == "(Tokyo-Hot)(n0102)別の作品 別の人")
                .map(|(id, _)| id)
                .expect("made folder");
            assert_eq!(world.cloud.parent_of("v2").as_deref(), Some(made.as_str()));
            assert_eq!(world.cloud.parent_of("p2").as_deref(), Some(made.as_str()));
        }
    }
}

/// LIB-B46/ORG2-5: undo progress total counts only the rows the undo acts on.
#[tokio::test]
async fn lib_b46_undo_progress_counts_only_actionable_rows() {
    let mut world = pair_and_own_world().await;
    let plan = world.plan(&["box"], "dest", true);
    {
        let mut state = lock(&world.cloud.state);
        state.nodes.get_mut("v2").unwrap().name = "renamed.wmv".into();
    }
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    let entries = world.journal(&run_id);
    assert!(entries.iter().any(
        |entry| entry.entry_id == "v2" && entry.outcome == OrganizeEntryOutcome::SkippedChanged
    ));
    world.undo().await;
    let done = next_event_until(&mut world, |event| {
        event.status == OrganizeRunStatus::Undone
    })
    .await;
    assert_eq!(done.total, 1);
    assert_eq!(done.done + done.failed, done.total);
    assert_eq!(world.status().unwrap().undo.restored, 2);
}

/// LIB-B40/ORG2-6: a made folder that cannot be found is left as gone, not
/// counted as trashed.
#[tokio::test]
async fn lib_b40_missing_made_folder_is_left_gone_not_counted_as_trashed() {
    let mut world = own_folder_world().await;
    run_to_done(&mut world, &["box"]).await;
    let made = world
        .cloud
        .children_of("dest")
        .into_iter()
        .find(|(_, node)| node.name == "n0102.別の作品.別の人")
        .map(|(id, _)| id)
        .expect("made folder");
    world.cloud.remove_node(&made);
    let result = world.undo_to_end().await;
    assert_eq!(result.restored, 1);
    assert_eq!(result.trashed_folders, 0);
    assert_eq!(result.left.len(), 1);
    assert_eq!(
        result.left[0].reason,
        mypikpak_domain::library::OrganizeUndoLeftReason::Gone
    );
    assert_eq!(world.cloud.parent_of("v2").as_deref(), Some("box"));
}

/// LIB-B46/LIB-B44: undo moves entries with the same source and target in one
/// request and settles them from the batch answer.
#[tokio::test]
async fn lib_b46_undo_batches_entries_with_the_same_source_and_target() {
    let mut world = batched_own_world().await;
    let run_id = run_to_done(&mut world, &["box"]).await;
    world.cloud.reset_requests();
    let result = world.undo_to_end().await;
    assert_eq!(result.restored, 2);
    assert_eq!(result.trashed_folders, 1);
    assert!(result.left.is_empty());
    let entries = world.journal(&run_id);
    let files: Vec<_> = entries
        .iter()
        .filter(|entry| !entry.is_folder_create)
        .collect();
    assert_eq!(files.len(), 2);
    assert!(
        files
            .iter()
            .all(|entry| entry.outcome == OrganizeEntryOutcome::Undone)
    );
    assert!(files[0].request_id.is_some());
    assert_eq!(files[0].request_id, files[1].request_id);
    assert_eq!(world.cloud.parent_of("v2").as_deref(), Some("box"));
    assert_eq!(world.cloud.parent_of("p2").as_deref(), Some("box"));
}

async fn three_batch_world() -> World {
    let world = pair_and_own_world().await;
    for index in 0..250 {
        let id = format!("p{index}");
        let name = "n0102.jpg";
        world.add_index(&id, Some("box"), name, false, "image", Some(10));
        world
            .cloud
            .add_node(&id, Some("box"), name, false, Some(PAST_TIME));
    }
    world.cloud.add_node(
        "user-folder",
        Some("dest"),
        "user folder",
        true,
        Some(PAST_TIME),
    );
    world
}

#[tokio::test]
async fn lib_b39_b46_crash_sweep_pair_and_three_batches_in_both_directions() {
    let mut probe = three_batch_world().await;
    run_to_done(&mut probe, &["box"]).await;
    let forward = probe.cloud.request_count();
    probe.cloud.reset_requests();
    assert_eq!(probe.undo_to_end().await.restored, 253);
    let reverse = probe.cloud.request_count();
    for undo in [false, true] {
        for index in 1..=if undo { reverse } else { forward } {
            for after in [false, true] {
                let mut world = three_batch_world().await;
                let plan = world.plan(&["box"], "dest", true);
                if undo {
                    world.start(&plan.plan_id, None).await;
                    assert!(!world.wait_end().await);
                    world.cloud.reset_requests();
                }
                if after {
                    world.cloud.arm_crash_after(index);
                } else {
                    world.cloud.arm_crash_before(index);
                }
                let run_id = if undo {
                    world.undo().await
                } else {
                    world.start(&plan.plan_id, None).await
                };
                assert!(
                    world.wait_end().await,
                    "undo={undo} request={index} after={after}"
                );
                world.restart();
                if undo {
                    assert_eq!(world.undo().await, run_id);
                } else {
                    assert_eq!(world.resume().await, run_id);
                    assert!(!world.wait_end().await);
                    assert_final_tree(&world);
                    let entries = world.journal(&run_id);
                    let made = entries
                        .iter()
                        .find(|entry| entry.is_folder_create)
                        .unwrap()
                        .made_folder
                        .as_deref()
                        .unwrap();
                    for n in 0..250 {
                        assert_eq!(
                            world.cloud.parent_of(&format!("p{n}")).as_deref(),
                            Some(made)
                        );
                    }
                    assert_eq!(world.undo().await, run_id);
                }
                assert!(!world.wait_end().await);
                let status = world.status().unwrap();
                assert_eq!(status.run.status, OrganizeRunStatus::Undone);
                assert_eq!(status.undo.restored, 253);
                let entries = world.journal(&run_id);
                assert_eq!(entries.len(), 254);
                assert_eq!(world.cloud.parent_of("unit1").as_deref(), Some("box"));
                assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("box"));
                assert_eq!(world.cloud.parent_of("v2").as_deref(), Some("box"));
                for n in 0..250 {
                    assert_eq!(
                        world.cloud.parent_of(&format!("p{n}")).as_deref(),
                        Some("box")
                    );
                }
                let made = entries
                    .iter()
                    .find(|entry| entry.is_folder_create)
                    .unwrap()
                    .made_folder
                    .as_deref()
                    .unwrap();
                assert_eq!(world.cloud.trashed(), vec![made.to_owned()]);
                assert!(world.cloud.children_of(made).is_empty());
                assert_eq!(
                    world.cloud.parent_of("user-folder").as_deref(),
                    Some("dest")
                );
                world.cloud.reset_requests();
                assert_eq!(world.undo().await, run_id);
                assert_eq!(world.cloud.request_count(), 0);
            }
        }
    }
}

#[tokio::test]
async fn lib_b39_a_batch_receipt_resolves_every_id_without_fallback_reads() {
    let mut baseline = batched_own_world().await;
    run_to_done(&mut baseline, &["box"]).await;
    let expected_heads = lock(&baseline.cloud.state).heads;
    let mut world = batched_own_world().await;
    let gate = world.cloud.arm_gate();
    let plan = world.plan(&["box"], "dest", true);
    let run = world.start(&plan.plan_id, None).await;
    gate.entered.await.unwrap();
    gate.release.send(()).unwrap();
    assert!(!world.wait_end().await);
    world.cloud.push_fault(Fault::UnknownCarried);
    let gate = world.cloud.arm_gate();
    assert_eq!(world.undo().await, run);
    gate.entered.await.unwrap();
    gate.release.send(()).unwrap();
    assert!(!world.wait_end().await);
    let state = lock(&world.cloud.state);
    assert_eq!(state.receipt_lookups, 1);
    assert_eq!(state.reconciliations, 1);
    assert_eq!(state.heads, expected_heads + 3);
    drop(state);
    assert_eq!(world.status().unwrap().undo.restored, 2);
}

#[tokio::test]
async fn lib_b50a_stopped_undo_blocks_a_new_plan_after_restart() {
    let mut world = own_folder_world().await;
    let run = run_to_done(&mut world, &["box"]).await;
    world
        .cloud
        .push_fault(Fault::Error(DomainError::UploadLimitExceeded));
    assert_eq!(world.undo().await, run);
    assert!(!world.wait_end().await);
    world.restart();
    let plan = world.plan(&["box"], "dest", true);
    assert_eq!(
        world
            .service
            .organize_start(&world.sid, &plan.plan_id, None, None)
            .await,
        Err(DomainError::UndoUnfinished)
    );
    assert_eq!(
        world.service.organize_resume(&world.sid, None).await,
        Err(DomainError::OperationNotFound)
    );
    assert_eq!(world.status().unwrap().run.run_id, run);
    assert_eq!(world.undo().await, run);
    assert!(!world.wait_end().await);
    assert_eq!(
        world.status().unwrap().run.status,
        OrganizeRunStatus::Undone
    );
}

#[tokio::test]
async fn lib_b48_undo_of_an_unapplied_forward_request_restores_nothing() {
    let mut world = pair_world().await;
    let plan = world.plan(&["box"], "dest", true);
    world
        .cloud
        .push_fault(Fault::Error(DomainError::UploadLimitExceeded));
    world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    let writes = world.cloud.write_count();
    assert_eq!(world.undo_to_end().await.restored, 0);
    assert_eq!(world.cloud.write_count(), writes);
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("box"));
}

#[tokio::test]
async fn lib_b49_a_final_name_without_the_run_id_is_never_adopted_at_rename() {
    let mut world = own_folder_world().await;
    let plan = world.plan(&["box"], "dest", true);
    let gate = world.cloud.arm_gate();
    let run = world.start(&plan.plan_id, None).await;
    gate.entered.await.unwrap();
    let pending = world.journal(&run);
    assert_eq!(pending.iter().filter(|entry| entry.is_folder_create && entry.outcome == OrganizeEntryOutcome::Pending).count(), 1);
    world.cloud.add_node(
        "foreign",
        Some("dest"),
        "n0102.別の作品.別の人",
        true,
        Some(FUTURE_TIME),
    );
    gate.release.send(()).unwrap();
    assert!(!world.wait_end().await);
    assert_eq!(world.cloud.parent_of("v2").as_deref(), Some("box"));
    assert_eq!(world.cloud.parent_of("foreign").as_deref(), Some("dest"));
    assert!(world.cloud.children_of("foreign").is_empty());
    assert_eq!(world.status().unwrap().run.status, OrganizeRunStatus::Done);
}

#[tokio::test]
async fn lib_b48_terminal_storage_failure_never_announces_done() {
    let mut world = pair_world().await;
    world.sql("CREATE TRIGGER reject_finish BEFORE UPDATE ON library_organize_runs WHEN NEW.status='done' BEGIN SELECT RAISE(ABORT, 'fixture'); END");
    let plan = world.plan(&["box"], "dest", true);
    let run = world.start(&plan.plan_id, None).await;
    let end = next_event_until(&mut world, |event| {
        matches!(
            event.status,
            OrganizeRunStatus::Stopped | OrganizeRunStatus::Done
        )
    })
    .await;
    assert_eq!(end.status, OrganizeRunStatus::Stopped);
    assert_eq!(end.error_code.as_deref(), Some("storage_failed"));
    assert_eq!(world.status().unwrap().run.run_id, run);
    world.sql("DROP TRIGGER reject_finish");
    assert_eq!(world.resume().await, run);
    assert!(!world.wait_end().await);
    assert_eq!(world.status().unwrap().run.status, OrganizeRunStatus::Done);
}

#[tokio::test]
async fn lib_b51_undo_refreshes_remaining_batches_after_an_app_write() {
    let mut world = three_batch_world().await;
    let run = run_to_done(&mut world, &["box"]).await;
    let last_batch_id = world
        .journal(&run)
        .into_iter()
        .find(|entry| !entry.is_folder_create && entry.made_folder.is_some())
        .unwrap()
        .entry_id;
    let gate = world.cloud.arm_gate();
    assert_eq!(world.undo().await, run);
    gate.entered.await.unwrap();
    world.cloud.set_node_parent(&last_batch_id, "user-folder");
    gate.release.send(()).unwrap();
    assert!(!world.wait_end().await);
    assert_eq!(
        world.cloud.parent_of(&last_batch_id).as_deref(),
        Some("user-folder")
    );
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Undone);
    assert_eq!(status.undo.restored, 252);
    assert!(
        status
            .undo
            .left
            .iter()
            .any(|entry| entry.entry_id == last_batch_id)
    );
}

#[tokio::test]
async fn lib_b48_failed_recovery_read_keeps_the_request_for_undo() {
    let mut world = pair_world().await;
    let plan = world.plan(&["box"], "dest", true);
    world
        .cloud
        .push_fault(Fault::Error(DomainError::UploadLimitExceeded));
    let run = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    let pending = world
        .journal(&run)
        .into_iter()
        .find(|entry| entry.entry_id == "v1")
        .unwrap();
    assert_eq!(pending.outcome, OrganizeEntryOutcome::Pending);
    world.cloud.set_node_parent("v1", "unit1");
    lock(&world.cloud.state).head_error = Some(DomainError::NetworkFailed);
    assert_eq!(world.resume().await, run);
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.error_code.as_deref(), Some("network_failed"));
    let entries = world.journal(&run);
    let after = entries.iter().find(|entry| entry.entry_id == "v1").unwrap();
    assert_eq!(after.outcome, pending.outcome);
    assert_eq!(after.request_id, pending.request_id);
    assert_eq!(world.undo_to_end().await.restored, 1);
    assert_eq!(world.cloud.parent_of("v1").as_deref(), Some("box"));
}

#[tokio::test]
async fn lib_b48_changed_pending_file_invalidates_the_rest_of_its_group() {
    let mut world = pair_world().await;
    let plan = world.plan(&["box"], "dest", true);
    world
        .cloud
        .push_fault(Fault::Error(DomainError::UploadLimitExceeded));
    let run = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    lock(&world.cloud.state).nodes.get_mut("v1").unwrap().name = "changed.wmv".into();
    assert_eq!(world.resume().await, run);
    assert!(!world.wait_end().await);
    assert_eq!(world.cloud.parent_of("unit1").as_deref(), Some("box"));
    let rows = world.journal(&run);
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|row| row.outcome == OrganizeEntryOutcome::SkippedChanged)
    );
}

/// ORG4-1: ten unknown ids, the first reconcile read refused with a delay ->
/// one read, the wait honors the delay, and afterwards every file is in place.
#[tokio::test(start_paused = true)]
async fn org4_1_reconcile_rate_limit_stops_after_one_read_waits_and_finishes() {
    let mut world = World::new_drive().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    let video = "(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと.wmv";
    world.add_index("v", Some("box"), video, false, "video", Some(1_000));
    world
        .cloud
        .add_node("root", None, "root", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("dest", Some("root"), "整理后", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("box", Some("root"), "未整理", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("v", Some("box"), video, false, Some(PAST_TIME));
    for i in 0..9_u32 {
        let id = format!("p{i}");
        world.add_index(&id, Some("box"), "n0501.jpg", false, "image", Some(10));
        world
            .cloud
            .add_node(&id, Some("box"), "n0501.jpg", false, Some(PAST_TIME));
    }
    let plan = world.plan(&["box"], "dest", true);
    world.cloud.reset_requests();
    {
        let mut state = lock(&world.cloud.state);
        state.move_apply_then_unknown = true;
        state
            .get_entry_errors
            .push_back(DomainError::RateLimitedFor(7_000));
    }
    let run_id = world.start(&plan.plan_id, None).await;
    let waiting = next_event_until(&mut world, |event| {
        event.error_code.as_deref() == Some("rate_limited")
    })
    .await;
    assert_eq!(waiting.status, OrganizeRunStatus::Running);
    assert_eq!(
        world.cloud.get_entry_count(),
        1,
        "reconcile must stop reading further ids on the first rate limit"
    );
    let status = world.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.error_code.as_deref(), Some("rate_limited"));
    let resume_at = status.run.resume_at.expect("wait timestamp");
    assert_eq!(resume_at - status.run.updated_at, 7_000);
    tokio::time::advance(Duration::from_millis(6_900)).await;
    tokio::task::yield_now().await;
    assert_eq!(world.cloud.get_entry_count(), 1);
    tokio::time::advance(Duration::from_millis(100)).await;
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Done);
    let made = world
        .cloud
        .children_of("dest")
        .into_iter()
        .find(|(_, node)| node.name == "(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと")
        .map(|(id, _)| id)
        .expect("made folder");
    assert_eq!(world.cloud.parent_of("v").as_deref(), Some(made.as_str()));
    for i in 0..9_u32 {
        assert_eq!(
            world.cloud.parent_of(&format!("p{i}")).as_deref(),
            Some(made.as_str())
        );
    }
}

/// LIB-B55: an entry the group listing does not show may be deleted, moved
/// again or back already; the undo reads it once and says which.
#[tokio::test]
async fn lib_b55_undo_tells_deleted_moved_and_returned_entries_apart() {
    let mut world = World::new().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    let video = "(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと.wmv";
    world.add_index("v", Some("box"), video, false, "video", Some(1_000));
    world
        .cloud
        .add_node("root", None, "root", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("dest", Some("root"), "整理后", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("box", Some("root"), "未整理", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("v", Some("box"), video, false, Some(PAST_TIME));
    for i in 0..25_u32 {
        let id = format!("p{i}");
        world.add_index(&id, Some("box"), "n0501.jpg", false, "image", Some(10));
        world
            .cloud
            .add_node(&id, Some("box"), "n0501.jpg", false, Some(PAST_TIME));
    }
    run_to_done(&mut world, &["box"]).await;
    world
        .cloud
        .add_node("elsewhere", Some("root"), "别处", true, Some(PAST_TIME));
    for id in ["p0", "p1", "p2"] {
        world.cloud.remove_node(id);
    }
    for id in ["p3", "p4"] {
        world.cloud.set_node_parent(id, "elsewhere");
    }
    world.cloud.set_node_parent("p5", "box");
    world.cloud.reset_requests();
    lock(&world.cloud.state).heads = 0;
    let undo = world.undo_to_end().await;
    // 26 entries: 3 deleted, 2 moved again, 1 back already, 20 moved back now.
    assert_eq!(undo.restored, 21);
    assert_eq!(undo.trashed_folders, 1);
    assert_eq!(undo.left_total, 5);
    let left_as = |reason: OrganizeUndoLeftReason| {
        let mut ids: Vec<_> = undo
            .left
            .iter()
            .filter(|item| item.reason == reason)
            .map(|item| item.entry_id.clone())
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(left_as(OrganizeUndoLeftReason::Gone), ["p0", "p1", "p2"]);
    assert_eq!(left_as(OrganizeUndoLeftReason::MovedAgain), ["p3", "p4"]);
    assert_eq!(world.cloud.parent_of("p5").as_deref(), Some("box"));
    // One read for each of the 6 absent entries and one for the made folder.
    assert_eq!(lock(&world.cloud.state).heads, 7);
}

/// ORG4-4: missing non-destination target checks destination, settles the
/// group Left with reason `changed`, and continues the run.
#[tokio::test]
async fn org4_4_missing_non_destination_target_continues_as_changed() {
    let mut world = pair_and_own_world().await;
    let plan = world.plan(&["box"], "dest", true);
    let gate = world.cloud.arm_gate();
    let run_id = world.start(&plan.plan_id, None).await;
    gate.entered.await.unwrap();
    world.cloud.remove_node("unit1");
    world
        .cloud
        .push_fault(Fault::Error(DomainError::DriveNotFound));
    gate.release.send(()).unwrap();
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Done);
    assert_eq!(
        status.counts,
        OrganizeRunCounts {
            total: 2,
            done: 2,
            moved: 1,
            skipped: 1,
            failed: 0,
        }
    );
    assert_eq!(status.issues.len(), 1);
    assert_eq!(status.issues[0].outcome, OrganizeIssueOutcome::Skipped);
    assert_eq!(status.issues[0].reason, "changed");
    assert_eq!(status.issues[0].name, "n0101.星降る夜の手紙.朝霧みなと");
    let entries = world.journal(&run_id);
    for id in ["v1", "unit1"] {
        let row = entries.iter().find(|entry| entry.entry_id == id).unwrap();
        assert_eq!(row.outcome, OrganizeEntryOutcome::Left);
        assert_eq!(row.left_reason.as_deref(), Some("changed"));
    }
}

/// ORG4-5: a Left row without a named reason gets the neutral `left` code,
/// never `destination_missing`.
#[tokio::test]
async fn org4_5_left_without_named_reason_gets_neutral_left_code() {
    let mut world = move_only_world().await;
    let plan = world.plan(&["box"], "dest", true);
    world
        .cloud
        .push_fault(Fault::Error(DomainError::UploadLimitExceeded));
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    world.sql(&format!(
        "UPDATE library_organize_entries SET intended_parent='' WHERE run_id='{run_id}' AND entry_id='u2'"
    ));
    assert_eq!(world.resume().await, run_id);
    assert!(!world.wait_end().await);
    let entries = world.journal(&run_id);
    let u2 = entries.iter().find(|entry| entry.entry_id == "u2").unwrap();
    assert_eq!(u2.outcome, OrganizeEntryOutcome::Left);
    assert_eq!(u2.left_reason.as_deref(), Some("left"));
    let status = world.status().unwrap();
    assert_eq!(status.issues.len(), 1);
    assert_eq!(status.issues[0].outcome, OrganizeIssueOutcome::Skipped);
    assert_eq!(status.issues[0].reason, "left");
}

/// ORG4-6: a strict list that rejects a row (`DriveInvalidResponse`) defers an
/// 801-entry group without per-entry head reads (at most 3 requests, nothing
/// moved, journal unchanged).
#[tokio::test]
async fn org4_6_strict_list_invalid_response_defers_801_entries_without_head_fanout() {
    let mut world = World::new_drive().await;
    world.add_index("dest", Some("root"), "整理后", true, "folder", None);
    world.cover("dest");
    world.add_index("box", Some("root"), "未整理", true, "folder", None);
    world.cover("box");
    let video = "(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと.wmv";
    world.add_index("v", Some("box"), video, false, "video", Some(1_000));
    {
        let mut conn = Connection::open(&world.path).unwrap();
        let tx = conn.transaction().unwrap();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes) VALUES('a',1,?1,'box','n0501.jpg','n0501.jpg','file','image',10)",
                )
                .unwrap();
            for i in 0..800_u32 {
                stmt.execute([format!("p{i}")]).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    world
        .cloud
        .add_node("root", None, "root", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("dest", Some("root"), "整理后", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("box", Some("root"), "未整理", true, Some(PAST_TIME));
    world
        .cloud
        .add_node("v", Some("box"), video, false, Some(PAST_TIME));
    for i in 0..800_u32 {
        world.cloud.add_node(
            &format!("p{i}"),
            Some("box"),
            "n0501.jpg",
            false,
            Some(PAST_TIME),
        );
    }
    let plan = world.plan(&["box"], "dest", true);
    world.cloud.reset_requests();
    lock(&world.cloud.state).list_error_at_page = Some((2, DomainError::DriveInvalidResponse));
    let run_id = world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    assert!(
        world.cloud.request_count() <= 3,
        "bad listing row used {} requests",
        world.cloud.request_count()
    );
    assert_eq!(world.cloud.write_count(), 0);
    assert_eq!(world.cloud.children_of("box").len(), 801);
    let entries = world.journal(&run_id);
    assert!(
        entries
            .iter()
            .all(|entry| entry.outcome == OrganizeEntryOutcome::Planned)
    );
    let status = world.status().unwrap();
    assert_eq!(status.run.status, OrganizeRunStatus::Stopped);
    assert_eq!(
        status.run.error_code.as_deref(),
        Some("drive_invalid_response")
    );
    assert_eq!(world.resume().await, run_id);
    assert!(!world.wait_end().await);
    assert_eq!(world.status().unwrap().run.status, OrganizeRunStatus::Done);
    assert!(world.cloud.children_of("box").is_empty());
}

/// LIB-B52: a group with one failed file counts as failed in progress events
/// and status.
#[tokio::test]
async fn lib_b52_a_group_with_one_failed_file_is_failed() {
    let mut world = pair_world().await;
    let plan = world.plan(&["box"], "dest", true);
    let gate1 = world.cloud.arm_gate();
    let gate2 = world.cloud.arm_gate();
    world.start(&plan.plan_id, None).await;
    gate1.entered.await.unwrap();
    gate1.release.send(()).unwrap();
    gate2.entered.await.unwrap();
    world
        .cloud
        .push_fault(Fault::Error(DomainError::NetworkFailed));
    gate2.release.send(()).unwrap();
    let end = next_event_until(&mut world, |event| {
        event.status == OrganizeRunStatus::Stopped
    })
    .await;
    assert_eq!(end.total, 1);
    assert_eq!(end.done, 1);
    assert_eq!(end.moved, 0);
    assert_eq!(end.skipped, 0);
    assert_eq!(end.failed, 1);
    let status = world.status().unwrap();
    assert_eq!(
        status.counts,
        OrganizeRunCounts {
            total: 1,
            done: 1,
            moved: 0,
            skipped: 0,
            failed: 1,
        }
    );
    assert!(status.can_undo);
    assert_eq!(status.issues_total, 1);
    assert_eq!(status.issues.len(), 1);
    assert_eq!(status.issues[0].outcome, OrganizeIssueOutcome::Failed);
    assert_eq!(status.issues[0].reason, "failed");
    assert_eq!(status.issues[0].name, "n0101.星降る夜の手紙.朝霧みなと");
}

/// LIB-B53: 760 groups with 300 issues returns at most 200 issues with
/// `issues_total == 300`, and caps `undo.left` at 200 with `left_total`.
#[tokio::test]
async fn lib_b53_760_groups_with_300_issues_caps_issues_and_undo_left_at_200() {
    let world = World::new().await;
    let run = OrganizeRun {
        run_id: "run-760".to_owned(),
        plan_id: "plan-760".to_owned(),
        status: OrganizeRunStatus::Done,
        destination_id: "dest".to_owned(),
        all_together: true,
        created_at: 10,
        started_at: 10,
        updated_at: 20,
        finished_at: Some(20),
        error_code: None,
        resume_at: None,
    };
    let mut entries = Vec::with_capacity(760);
    for i in 0..760_u32 {
        let (outcome, left_reason) = if i < 150 {
            (OrganizeEntryOutcome::Failed, None)
        } else if i < 300 {
            (OrganizeEntryOutcome::Left, Some("name_taken".to_owned()))
        } else {
            (OrganizeEntryOutcome::Moved, None)
        };
        entries.push(OrganizeJournalEntry {
            run_id: run.run_id.clone(),
            seq: i,
            group_key: format!("tokyo_hot|n{i:04}"),
            entry_id: format!("u{i}"),
            name: format!("n{i:04}.星降る夜の手紙.朝霧みなと"),
            parent_before: "box".to_owned(),
            intended_parent: "dest".to_owned(),
            request_id: None,
            outcome,
            made_folder: None,
            is_folder_create: false,
            updated_at: 20,
            left_reason,
            undo_request: false,
            undo_left_reason: (300..550)
                .contains(&i)
                .then_some(OrganizeUndoLeftReason::Gone),
        });
    }
    world
        .store
        .organize_insert_run("a", &run, &entries)
        .unwrap();
    let status = world.status().unwrap();
    assert_eq!(
        status.counts,
        OrganizeRunCounts {
            total: 760,
            done: 760,
            moved: 460,
            skipped: 150,
            failed: 150,
        }
    );
    assert!(status.can_undo);
    assert_eq!(status.issues.len(), 200);
    assert_eq!(status.issues_total, 300);
    assert_eq!(status.undo.left.len(), 200);
    assert_eq!(status.undo.left_total, 250);
}

/// LIB-B58: event numbers continue across resume and undo without resetting,
/// and status.seq is never above the events that follow it.
#[tokio::test]
async fn lib_b58_event_seq_continues_across_resume_and_undo_and_status_stays_below_following_events()
 {
    let mut world = pair_and_own_world().await;
    assert_eq!(world.service.organize_event_seq(), 0);
    assert!(world.status().is_none());
    let plan = world.plan(&["box"], "dest", true);
    let gate = world.cloud.arm_gate();
    let run_id = world.start(&plan.plan_id, None).await;
    gate.entered.await.unwrap();
    world
        .service
        .organize_stop(&world.sid, Some(&run_id))
        .unwrap();
    gate.release.send(()).unwrap();
    let mut last_seq = 0_u64;
    loop {
        let event = next_event_until(&mut world, |_| true).await;
        assert!(event.seq > last_seq);
        last_seq = event.seq;
        if event.status == OrganizeRunStatus::Stopped {
            break;
        }
    }
    let stopped_status = world.status().unwrap();
    assert_eq!(stopped_status.seq, last_seq);

    assert_eq!(world.resume().await, run_id);
    let first_after_resume = next_event_until(&mut world, |_| true).await;
    assert!(first_after_resume.seq > stopped_status.seq);
    last_seq = first_after_resume.seq;
    if first_after_resume.status != OrganizeRunStatus::Done {
        loop {
            let event = next_event_until(&mut world, |_| true).await;
            assert!(event.seq > last_seq);
            last_seq = event.seq;
            if event.status == OrganizeRunStatus::Done {
                break;
            }
        }
    }
    let done_status = world.status().unwrap();
    assert_eq!(done_status.seq, last_seq);

    assert_eq!(world.undo().await, run_id);
    let first_undo = next_event_until(&mut world, |_| true).await;
    assert!(first_undo.seq > done_status.seq);
    last_seq = first_undo.seq;
    if first_undo.status != OrganizeRunStatus::Undone {
        loop {
            let event = next_event_until(&mut world, |_| true).await;
            assert!(event.seq > last_seq);
            last_seq = event.seq;
            if event.status == OrganizeRunStatus::Undone {
                break;
            }
        }
    }
    assert_eq!(world.status().unwrap().seq, last_seq);
}

/// LIB-B59: an undo that hits the refusal cap ends with `rate_limit_gave_up`
/// (stopped undo, not waiting) and stays resumable as an undo.
#[tokio::test(start_paused = true)]
async fn lib_b59_undo_ends_with_rate_limit_gave_up_after_too_many_refusals() {
    let mut world = own_folder_world().await;
    let run_id = run_to_done(&mut world, &["box"]).await;
    for _ in 0..5 {
        world
            .cloud
            .push_fault(Fault::Error(DomainError::RateLimited));
    }
    assert_eq!(world.undo().await, run_id);
    for expected_ms in [60_000_i64, 120_000, 300_000, 300_000] {
        next_event_until(&mut world, |event| {
            event.status == OrganizeRunStatus::Undoing
                && event.error_code.as_deref() == Some("rate_limited")
        })
        .await;
        let status = world.status().unwrap();
        assert_eq!(
            status.run.resume_at.unwrap() - status.run.updated_at,
            expected_ms
        );
        tokio::time::advance(Duration::from_millis(expected_ms as u64)).await;
    }
    let stopped = next_event_until(&mut world, |event| {
        event.status == OrganizeRunStatus::Undone
            || (event.status == OrganizeRunStatus::Undoing
                && event.error_code.is_some()
                && event.error_code.as_deref() != Some("rate_limited"))
    })
    .await;
    assert_eq!(stopped.status, OrganizeRunStatus::Undoing);
    assert_eq!(stopped.error_code.as_deref(), Some("rate_limit_gave_up"));
    let status = world.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.status, OrganizeRunStatus::Undoing);
    assert_eq!(status.run.error_code.as_deref(), Some("rate_limit_gave_up"));
    assert_eq!(status.run.resume_at, None);
    assert!(status.can_undo);
}

/// LIB-B59: a restart while waiting on a rate limit reads `interrupted` with
/// no `resume_at` in both forward and undo directions.
#[tokio::test(start_paused = true)]
async fn lib_b59_restart_during_rate_limit_wait_reads_interrupted_in_both_directions() {
    // Forward direction.
    let mut forward = pair_and_own_world().await;
    let plan = forward.plan(&["box"], "dest", true);
    forward
        .cloud
        .push_fault(Fault::Error(DomainError::RateLimitedFor(5_000)));
    let forward_id = forward.start(&plan.plan_id, None).await;
    next_event_until(&mut forward, |event| {
        event.error_code.as_deref() == Some("rate_limited")
    })
    .await;
    let live_forward = forward.status().unwrap();
    assert_eq!(live_forward.run.status, OrganizeRunStatus::Running);
    assert_eq!(live_forward.run.error_code.as_deref(), Some("rate_limited"));
    assert!(live_forward.run.resume_at.is_some());
    forward.restart();
    let restarted_forward = forward.status().unwrap();
    assert_eq!(restarted_forward.run.run_id, forward_id);
    assert_eq!(restarted_forward.run.status, OrganizeRunStatus::Stopped);
    assert_eq!(
        restarted_forward.run.error_code.as_deref(),
        Some("interrupted")
    );
    assert_eq!(restarted_forward.run.resume_at, None);

    // Undo direction.
    let mut back = own_folder_world().await;
    let undo_id = run_to_done(&mut back, &["box"]).await;
    back.cloud
        .push_fault(Fault::Error(DomainError::RateLimitedFor(5_000)));
    assert_eq!(back.undo().await, undo_id);
    next_event_until(&mut back, |event| {
        event.status == OrganizeRunStatus::Undoing
            && event.error_code.as_deref() == Some("rate_limited")
    })
    .await;
    let live_undo = back.status().unwrap();
    assert_eq!(live_undo.run.status, OrganizeRunStatus::Undoing);
    assert_eq!(live_undo.run.error_code.as_deref(), Some("rate_limited"));
    assert!(live_undo.run.resume_at.is_some());
    assert!(!live_undo.can_undo);
    back.restart();
    let restarted_undo = back.status().unwrap();
    assert_eq!(restarted_undo.run.run_id, undo_id);
    assert_eq!(restarted_undo.run.status, OrganizeRunStatus::Undoing);
    assert_eq!(
        restarted_undo.run.error_code.as_deref(),
        Some("interrupted")
    );
    assert_eq!(restarted_undo.run.resume_at, None);
    assert!(restarted_undo.can_undo);
}

fn unread_notices(plan: &OrganizePlanStart) -> Vec<&str> {
    let mut ids: Vec<&str> = plan
        .notices
        .iter()
        .filter(|notice| notice.reason == OrganizeNoticeReason::IncompleteIndex)
        .map(|notice| notice.folder_id.as_str())
        .collect();
    ids.sort_unstable();
    ids
}

fn numbers(plan: &OrganizePlanStart) -> Vec<&str> {
    let mut numbers: Vec<&str> = plan
        .page
        .rows
        .iter()
        .filter(|row| row.decision != OrganizeDecision::LeftOut)
        .map(|row| row.key.number.as_str())
        .collect();
    numbers.sort_unstable();
    numbers
}

/// Two folders that nobody has listed, with a pair in one and a single video
/// in the other; the destination is known.
async fn unread_world() -> World {
    let world = World::new().await;
    world.allow_reads();
    world.add_unread_folder("dest", "root", "整理后");
    world.cover("dest");
    world.add_unread_folder("box1", "root", "未整理一");
    world.add_unread_folder("box2", "root", "未整理二");
    for (id, parent, name, folder) in [
        ("unit1", "box1", "n0101.星降る夜の手紙.朝霧みなと", true),
        (
            "v1",
            "box1",
            "(Tokyo-Hot)(n0101)星降る夜の手紙 朝霧みなと.wmv",
            false,
        ),
        ("v2", "box2", "n0102.別の作品.別の人.mp4", false),
    ] {
        world
            .cloud
            .add_node(id, Some(parent), name, folder, Some(PAST_TIME));
    }
    world
}

#[tokio::test]
async fn lib_b68_the_preview_reads_exactly_the_folders_the_index_lacks() {
    let world = unread_world().await;
    assert_eq!(
        unread_notices(&world.plan(&["box1", "box2"], "dest", true)),
        ["box1", "box2"]
    );
    let plan = world.preview(&["box1", "box2"]).await.unwrap();
    assert_eq!(world.cloud.take_reads(), ["box1", "box2"]);
    assert_eq!(numbers(&plan), ["101", "102"]);
    assert!(plan.notices.is_empty(), "{:?}", plan.notices);

    // What is known now is not read again.
    world.preview(&["box1", "box2"]).await.unwrap();
    assert!(world.cloud.take_reads().is_empty());
}

#[tokio::test]
async fn lib_b68_a_folder_found_by_a_read_is_read_in_the_next_round() {
    let world = unread_world().await;
    for (id, parent, name) in [("mid", "box2", "第二层"), ("deep", "mid", "第三层")] {
        world
            .cloud
            .add_node(id, Some(parent), name, true, Some(PAST_TIME));
    }
    world.cloud.add_node(
        "v3",
        Some("deep"),
        "n0103.深い作品.人.mp4",
        false,
        Some(PAST_TIME),
    );
    let plan = world.preview(&["box2"]).await.unwrap();
    assert_eq!(world.cloud.take_reads(), ["box2", "deep", "mid"]);
    assert_eq!(numbers(&plan), ["102", "103"]);
    assert!(plan.notices.is_empty(), "{:?}", plan.notices);
}

#[tokio::test]
async fn lib_b68_a_folder_that_cannot_be_read_keeps_its_notice_and_is_asked_again() {
    let world = unread_world().await;
    world.cloud.refuse_reads("box1", DomainError::DriveNotFound);
    let plan = world.preview(&["box1", "box2"]).await.unwrap();
    assert_eq!(world.cloud.take_reads(), ["box1", "box2"]);
    assert_eq!(unread_notices(&plan), ["box1"]);
    assert_eq!(numbers(&plan), ["102"]);

    lock(&world.cloud.reads).unreadable.clear();
    let again = world.preview(&["box1", "box2"]).await.unwrap();
    assert_eq!(world.cloud.take_reads(), ["box1"]);
    assert!(again.notices.is_empty(), "{:?}", again.notices);
    assert_eq!(numbers(&again), ["101", "102"]);
}

#[tokio::test]
async fn lib_b68_one_preview_reads_40_folders_three_at_a_time() {
    let world = unread_world().await;
    let ids: Vec<String> = (0..45).map(|n| format!("many{n:02}")).collect();
    for id in &ids {
        world.add_unread_folder(id, "root", "未整理");
    }
    let picks: Vec<&str> = ids.iter().map(String::as_str).collect();
    let plan = world.preview(&picks).await.unwrap();
    assert_eq!(world.cloud.take_reads().len(), 40);
    assert_eq!(lock(&world.cloud.reads).most_at_once, 3);
    assert_eq!(unread_notices(&plan).len(), 5);
}

#[tokio::test]
async fn lib_b68_a_refusing_server_is_not_asked_for_the_rest() {
    let world = unread_world().await;
    let ids: Vec<String> = (0..12).map(|n| format!("many{n:02}")).collect();
    for id in &ids {
        world.add_unread_folder(id, "root", "未整理");
        world.cloud.refuse_reads(id, DomainError::RateLimited);
    }
    let picks: Vec<&str> = ids.iter().map(String::as_str).collect();
    let plan = world.preview(&picks).await.unwrap();
    assert_eq!(world.cloud.take_reads().len(), 3);
    assert_eq!(unread_notices(&plan).len(), 12);
}

/// One folder is read and the other refused in the same round: what the read
/// found is not asked for.
#[tokio::test]
async fn lib_b68_a_refusal_beside_a_success_ends_the_reading() {
    let world = unread_world().await;
    world
        .cloud
        .add_node("mid", Some("box1"), "第二层", true, Some(PAST_TIME));
    world.cloud.refuse_reads("box2", DomainError::RateLimited);
    let plan = world.preview(&["box1", "box2"]).await.unwrap();
    assert_eq!(world.cloud.take_reads(), ["box1", "box2"]);
    assert!(unread_notices(&plan).contains(&"box2"));
}

#[tokio::test]
async fn lib_b68_a_newer_preview_ends_the_older_one() {
    let world = unread_world().await;
    let ids: Vec<String> = (0..12).map(|n| format!("many{n:02}")).collect();
    for id in &ids {
        world.add_unread_folder(id, "root", "未整理");
    }
    let gates = [(); 3].map(|()| world.cloud.arm_gate());
    let service = Arc::clone(&world.service);
    let sid = world.sid.clone();
    let older = tokio::spawn(async move {
        service
            .organize_preview(&sid, ids, "dest".to_owned(), true)
            .await
    });
    let mut releases = Vec::new();
    for gate in gates {
        gate.entered.await.unwrap();
        releases.push(gate.release);
    }
    world.cloud.take_reads();

    let newer = world.preview(&["box1"]).await.unwrap();
    assert_eq!(numbers(&newer), ["101"]);
    for release in releases {
        release.send(()).unwrap();
    }
    assert_eq!(older.await.unwrap(), Err(DomainError::Cancelled));
    assert_eq!(world.cloud.take_reads(), ["box1"]);
    world
        .service
        .organize_plan_page(&world.sid, &newer.plan_id, None, 10)
        .expect("the plan of the newer preview is the stored one");
}

#[tokio::test]
async fn lib_b68_a_sign_out_ends_the_preview() {
    let world = unread_world().await;
    let gate = world.cloud.arm_gate();
    let service = Arc::clone(&world.service);
    let sid = world.sid.clone();
    let preview = tokio::spawn(async move {
        service
            .organize_preview(&sid, vec!["box1".to_owned()], "dest".to_owned(), true)
            .await
    });
    gate.entered.await.unwrap();
    world
        .session
        .logout(session_common::logout_session(&world.sid))
        .await
        .unwrap();
    gate.release.send(()).unwrap();
    assert_eq!(preview.await.unwrap(), Err(DomainError::SessionChanged));
}

struct SyncDone(UnboundedSender<()>);

impl SyncNotifier for SyncDone {
    fn finished(&self, _: &str, _: &BTreeSet<String>, _: &Result<SyncStats, DomainError>) {
        let _ = self.0.send(());
    }
}

/// Waits until discovery has taken the folder off the page.
async fn wait_no_work(world: &World, folder: &str, synced: &mut UnboundedReceiver<()>) {
    while world.work_state(folder) != ("outside".to_owned(), false) {
        tokio::time::timeout(budget(Duration::from_secs(10)), synced.recv())
            .await
            .unwrap_or_else(|_| panic!("no discovery followed: {:?}", world.work_state(folder)))
            .expect("the queue is gone");
    }
}

/// `unit1` holds one picture and nobody has listed it; `box` holds the videos.
async fn picture_world() -> (World, UnboundedReceiver<()>) {
    let world = pair_and_own_world().await;
    world.sql("DELETE FROM search_folder_coverage WHERE parent_id='unit1'");
    for (id, parent) in [("p1", "unit1"), ("p2", "box")] {
        world.add_index(id, Some(parent), "封面.jpg", false, "image", Some(1));
        world
            .cloud
            .add_node(id, Some(parent), "封面.jpg", false, Some(PAST_TIME));
    }
    let (tx, rx) = unbounded_channel();
    let queue = LibrarySyncQueue::new(world.store.clone(), Arc::new(SyncDone(tx)))
        .expect("library sync queue worker");
    world.service.attach_sync_queue(queue);
    (world, rx)
}

#[tokio::test]
async fn lib_b70_after_a_run_a_folder_with_pictures_only_is_no_work() {
    let (mut world, mut synced) = picture_world().await;
    world.set_work_metadata("box", "旧作品名");
    let plan = world.plan(&["box"], "dest", true);
    world.allow_reads();
    world.sql("DELETE FROM search_folder_coverage WHERE parent_id='box'");
    world.start(&plan.plan_id, None).await;
    assert!(!world.wait_end().await);
    wait_no_work(&world, "box", &mut synced).await;
    let reads = world.cloud.take_reads();
    assert_eq!(reads.iter().filter(|id| *id == "box").count(), 1);
    assert!(!reads.contains(&"dest".to_owned()), "dest is covered");
    assert_eq!(lock(&world.cloud.reads).most_at_once, 1);
}

#[tokio::test]
async fn lib_b70_after_an_undo_a_folder_with_pictures_only_is_no_work() {
    let (mut world, mut synced) = picture_world().await;
    run_to_done(&mut world, &["box"]).await;
    // The run looks at the folders it touched after it has ended; the undo is
    // to find the set still unread.
    tokio::time::timeout(budget(Duration::from_secs(10)), async {
        while lock(&world.cloud.reads).declined == 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the run asked for no folder");
    // The run put the video into the set, so discovery made it a work.
    world.sql("UPDATE search_index_entries SET parent_id='unit1' WHERE entry_id='v1'");
    world.set_work_metadata("unit1", "星降る夜の手紙");
    world.allow_reads();
    world.undo_to_end().await;
    wait_no_work(&world, "unit1", &mut synced).await;
    let reads = world.cloud.take_reads();
    assert_eq!(reads.iter().filter(|id| *id == "unit1").count(), 1);
    assert!(!reads.contains(&"box".to_owned()), "box is covered");
}

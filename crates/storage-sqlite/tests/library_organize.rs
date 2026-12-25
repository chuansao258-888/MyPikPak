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

use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use mypikpak_core::library::organize::{
    OrganizeCloud, OrganizeCloudEntry, OrganizeFuture, OrganizeMutationOutcome, OrganizePlanStart,
};
use mypikpak_core::library::{LibraryService, LibraryStore};
use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeDecision, OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeProgressEvent,
        OrganizeReason, OrganizeRunStatus, OrganizeStatusView,
    },
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};
use session_common::{Fixture, SessionService, login};
use tokio::sync::{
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
    receipts: HashMap<String, OrganizeMutationOutcome>,
    faults: VecDeque<Fault>,
    trashed: Vec<String>,
}

struct FakeCloud {
    state: Mutex<CloudState>,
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

    fn children_of(&self, parent: &str) -> Vec<(String, Node)> {
        lock(&self.state)
            .nodes
            .iter()
            .filter(|(_, node)| node.parent.as_deref() == Some(parent))
            .map(|(id, node)| (id.clone(), node.clone()))
            .collect()
    }

    fn request_count(&self) -> usize {
        lock(&self.state).requests
    }

    fn write_count(&self) -> usize {
        lock(&self.state).writes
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
                    state
                        .receipts
                        .insert(request_id.to_owned(), applied.clone());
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

    fn move_entry<'a>(
        &'a self,
        _session: &'a str,
        request_id: &'a str,
        entry_id: &'a str,
        target: &'a str,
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
                let applied = Self::apply_move(&mut state, entry_id, target);
                if matches!(applied, OrganizeMutationOutcome::Succeeded { .. }) {
                    state
                        .receipts
                        .insert(request_id.to_owned(), applied.clone());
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
                    state
                        .receipts
                        .insert(request_id.to_owned(), applied.clone());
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
            if lock(&self.state).receipts.contains_key(request_id) {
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
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            lock(&self.state)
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
                let state = lock(&self.state);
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
            let state = lock(&self.state);
            Ok(state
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
                .collect())
        })
    }
}

struct World {
    _dir: tempfile::TempDir,
    path: PathBuf,
    store: Arc<SqliteTransferStore>,
    session: Arc<SessionService>,
    sid: String,
    service: Arc<LibraryService>,
    cloud: Arc<FakeCloud>,
    event_tx: UnboundedSender<OrganizeProgressEvent>,
    event_rx: UnboundedReceiver<OrganizeProgressEvent>,
    crash_rx: UnboundedReceiver<()>,
}

impl World {
    async fn new() -> Self {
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
        service.attach_organize_cloud(cloud.clone());
        let world = Self {
            _dir: dir,
            path,
            store,
            session,
            sid,
            service,
            cloud,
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
        Connection::open(&self.path)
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

    fn cover(&self, id: &str) {
        Connection::open(&self.path)
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO search_folder_coverage(account_scope,generation,parent_id,complete,last_reconciled_at) VALUES('a',1,?1,1,1)",
                [id],
            )
            .unwrap();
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

    fn status(&self) -> Option<OrganizeStatusView> {
        self.service.organize_status(&self.sid).unwrap()
    }

    fn restart(&mut self) {
        let concrete = Arc::new(SqliteTransferStore::open(&self.path).unwrap());
        self.store = concrete.clone();
        let library_store: Arc<dyn LibraryStore> = concrete;
        let service = Arc::new(LibraryService::new(self.session.clone(), library_store));
        service.attach_organize_cloud(self.cloud.clone());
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
                            ) {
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
    world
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
        ".movie.mpk-abcdef123456.tmp",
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
async fn lib_b38_a_scrape_write_waits_for_one_group() {
    let mut world = move_only_world().await;
    let plan = world.plan(&["box"], "dest", true);
    let gate1 = world.cloud.arm_gate();
    let gate2 = world.cloud.arm_gate();
    let run_id = world.start(&plan.plan_id, None).await;
    gate1.entered.await.unwrap();
    // A scrape write queued behind the library write lock waits while group 1
    // is running.
    let service = world.service.clone();
    let acquired = Arc::new(AtomicBool::new(false));
    let acquired_task = Arc::clone(&acquired);
    let waiter = tokio::spawn(async move {
        let _guard = service.organize_write_lock_for_test().await;
        acquired_task.store(true, Ordering::SeqCst);
    });
    tokio::task::yield_now().await;
    assert!(!acquired.load(Ordering::SeqCst));
    gate1.release.send(()).unwrap();
    // Group 2 blocks on the fake provider while the waiter takes the lock
    // between groups, so it waits for at most one group.
    gate2.entered.await.unwrap();
    for _ in 0..100 {
        if acquired.load(Ordering::SeqCst) {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(acquired.load(Ordering::SeqCst));
    gate2.release.send(()).unwrap();
    waiter.await.unwrap();
    assert!(!world.wait_end().await);
    let status = world.status().unwrap();
    assert_eq!(status.run.run_id, run_id);
    assert_eq!(status.run.status, OrganizeRunStatus::Done);
}

#[tokio::test]
async fn lib_b38_a_user_move_gets_through() {
    let mut world = pair_and_own_world().await;
    let plan = world.plan(&["box"], "dest", true);
    let gate = world.cloud.arm_gate();
    let run_id = world.start(&plan.plan_id, None).await;
    gate.entered.await.unwrap();
    // While the organizer waits inside one call, a user action in 全部文件 is
    // not blocked by the organizer: the drive gate is per call.
    let outcome = world
        .cloud
        .move_entry(&world.sid, "user-req", "v2", "dest")
        .await
        .unwrap();
    assert!(matches!(outcome, OrganizeMutationOutcome::Succeeded { .. }));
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
    let failed = status
        .entries
        .iter()
        .filter(|entry| entry.outcome == OrganizeEntryOutcome::Failed)
        .count();
    assert_eq!(failed, 5);
    assert!(
        status
            .entries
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
        status
            .entries
            .iter()
            .all(|entry| entry.outcome == OrganizeEntryOutcome::Moved)
    );
}

#[tokio::test]
async fn lib_b39_refusal_stops_run_at_once_and_can_be_continued() {
    for (error, code) in [
        (DomainError::UploadLimitExceeded, "upload_limit_exceeded"),
        (DomainError::RateLimited, "rate_limited"),
    ] {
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
        let status = world.status().unwrap();
        assert!(
            status
                .entries
                .iter()
                .filter(|entry| entry.outcome != OrganizeEntryOutcome::Moved)
                .all(|entry| matches!(
                    entry.outcome,
                    OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Planned
                ))
        );
        assert!(
            status
                .entries
                .iter()
                .any(|entry| entry.outcome == OrganizeEntryOutcome::Pending)
        );
        // Cleared refusal: resume finishes the same run.
        assert_eq!(world.resume().await, run_id);
        assert!(!world.wait_end().await);
        let status = world.status().unwrap();
        assert_eq!(status.run.status, OrganizeRunStatus::Done);
        assert!(
            status
                .entries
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
    {
        let world = World::new().await;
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
        world
    }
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
    let result = world.service.organize_undo(&world.sid, None).await.unwrap();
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
    let result = world.service.organize_undo(&world.sid, None).await.unwrap();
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
    let result = world.service.organize_undo(&world.sid, None).await.unwrap();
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
    run_to_done(&mut world, &["box"]).await;
    let first = world.service.organize_undo(&world.sid, None).await.unwrap();
    assert_eq!(first.restored, 1);
    assert_eq!(first.trashed_folders, 1);
    let requests_before = world.cloud.request_count();
    let trash_before = world.cloud.trashed().len();
    let second = world.service.organize_undo(&world.sid, None).await.unwrap();
    assert_eq!(second.restored, 0);
    assert_eq!(second.trashed_folders, 0);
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
        elapsed <= Duration::from_millis(1_500),
        "plan took {elapsed:?}"
    );
}

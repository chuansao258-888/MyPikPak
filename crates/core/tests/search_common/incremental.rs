use std::{
    collections::VecDeque,
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use super::{session::Identity, store::MemStore};
use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{DriveFuture, DriveRemote},
    search::{
        AllPage, ChildPage, IndexedChild, LIST_ALL_PAGE_SIZE, ListedEntry, SearchClock,
        SearchFuture, SearchIndexSource, SearchService,
    },
    session::{LOGIN_OPERATION, SessionService},
    trash::{TrashFuture, TrashRemote},
};
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, DriveEntryDetail, DriveFacetQuery, DriveListQuery, DrivePage,
        EntryCategory, EntryId, EntryKind, FolderCreateOutcome, MutationOutcome, RenameOutcome,
    },
    error::DomainError,
    search::SearchIndexPhase,
    session::AccountScope,
    trash::{EmptyOutcome, RestoreOutcome, TrashListQuery, TrashPage},
};
use tokio::sync::oneshot;

const CATALOG: &str = include_str!("../../../../specs/providers/pikpak/catalog.json");

pub struct FakeClock {
    pub now_ms: AtomicI64,
    pub sleeps: Mutex<Vec<u32>>,
}

impl FakeClock {
    pub fn new(start_ms: i64) -> Self {
        Self {
            now_ms: AtomicI64::new(start_ms),
            sleeps: Mutex::default(),
        }
    }

    pub fn advance(&self, delta_ms: i64) {
        self.now_ms.fetch_add(delta_ms, Relaxed);
    }
}

impl SearchClock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.now_ms.load(Relaxed)
    }

    fn sleep(&self, ms: u32) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        self.sleeps.lock().unwrap().push(ms);
        self.now_ms.fetch_add(i64::from(ms), Relaxed);
        Box::pin(async {
            tokio::task::yield_now().await;
        })
    }
}

pub struct ProgrammableSource {
    pub list_all_enabled: bool,
    pub duplicate_list_all_token: bool,
    pub entries: Mutex<Vec<ListedEntry>>,
    pub sync_time: Mutex<String>,
    pub list_all_calls: AtomicUsize,
    pub crawl_calls: AtomicUsize,
    pub changes_calls: AtomicUsize,
    pub changes_sync_times: Mutex<Vec<String>>,
    pub changes_queue: Mutex<VecDeque<Result<AllPage, DomainError>>>,
    /// S9: optional one-shot gates consumed in order before each queued changes
    /// page returns, so a test can park the L3 task mid-run between pages.
    pub changes_gates: Mutex<VecDeque<oneshot::Receiver<()>>>,
    pub gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
}

impl Default for ProgrammableSource {
    fn default() -> Self {
        Self {
            list_all_enabled: true,
            duplicate_list_all_token: false,
            entries: Mutex::default(),
            sync_time: Mutex::new("sync-0".into()),
            list_all_calls: AtomicUsize::new(0),
            crawl_calls: AtomicUsize::new(0),
            changes_calls: AtomicUsize::new(0),
            changes_sync_times: Mutex::default(),
            changes_queue: Mutex::default(),
            changes_gates: Mutex::default(),
            gate: Mutex::default(),
        }
    }
}

impl ProgrammableSource {
    pub fn arm_gate(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (tx, rx) = oneshot::channel();
        let (rel_tx, rel_rx) = oneshot::channel();
        *self.gate.lock().unwrap() = Some((tx, rel_rx));
        (rx, rel_tx)
    }
}

impl SearchIndexSource for ProgrammableSource {
    fn list_children<'a>(
        &'a self,
        _scope: &'a AccountScope,
        parent: Option<&'a EntryId>,
        _cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage> {
        self.crawl_calls.fetch_add(1, Relaxed);
        let parent_id = parent.cloned();
        let items: Vec<IndexedChild> = self
            .entries
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.parent_id == parent_id)
            .map(|e| IndexedChild {
                entry: e.entry.clone(),
                created_at: e.created_at.clone(),
                shared: e.shared,
                uploaded: e.uploaded,
            })
            .collect();
        Box::pin(async move {
            Ok(ChildPage {
                items,
                next_cursor: None,
            })
        })
    }

    fn list_all<'a>(
        &'a self,
        _scope: &'a AccountScope,
        page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        if !self.list_all_enabled {
            return Box::pin(async { Err(DomainError::UnsupportedCapability) });
        }
        self.list_all_calls.fetch_add(1, Relaxed);
        let token = page_token.map(str::to_owned);
        Box::pin(async move {
            let gate = self.gate.lock().unwrap().take();
            if let Some((entered, release)) = gate {
                let _ = entered.send(());
                let _ = release.await;
            }
            let entries = self.entries.lock().unwrap().clone();
            let offset = token
                .as_deref()
                .and_then(|t| t.parse::<usize>().ok())
                .unwrap_or(0);
            let end = offset + LIST_ALL_PAGE_SIZE;
            let next_token = (end < entries.len()).then(|| {
                if self.duplicate_list_all_token {
                    offset.to_string()
                } else {
                    end.to_string()
                }
            });
            let sync_time = self.sync_time.lock().unwrap().clone();
            Ok(AllPage {
                items: entries
                    .into_iter()
                    .skip(offset)
                    .take(LIST_ALL_PAGE_SIZE)
                    .collect(),
                next_token,
                sync_time: Some(sync_time),
                skipped_entries: 0,
            })
        })
    }

    fn list_changes_since<'a>(
        &'a self,
        _scope: &'a AccountScope,
        sync_time: &'a str,
        _page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        self.changes_calls.fetch_add(1, Relaxed);
        self.changes_sync_times
            .lock()
            .unwrap()
            .push(sync_time.to_owned());
        let sync_time = sync_time.to_owned();
        Box::pin(async move {
            let gate = self.changes_gates.lock().unwrap().pop_front();
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            if let Some(next) = self.changes_queue.lock().unwrap().pop_front() {
                return next;
            }
            Ok(AllPage {
                items: Vec::new(),
                next_token: None,
                sync_time: Some(sync_time),
                skipped_entries: 0,
            })
        })
    }
}

pub fn make_entry(id: &str, name: &str, kind: EntryKind, modified: Option<&str>) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(id.into()),
        name: name.into(),
        kind,
        category: if kind == EntryKind::Folder {
            EntryCategory::Folder
        } else {
            EntryCategory::Doc
        },
        size_bytes: (kind == EntryKind::File).then_some(100),
        content_hash: None,
        modified_at: modified.map(str::to_owned),
        created_at: modified.map(str::to_owned),
        starred: false,
    }
}

pub struct Harness {
    pub capability: Arc<CapabilityService>,
    pub identity: Arc<Identity>,
    pub session: Arc<SessionService>,
    pub store: Arc<MemStore>,
    pub clock: Arc<FakeClock>,
    pub service: Arc<SearchService>,
}

impl Harness {
    pub fn new(source: Arc<ProgrammableSource>) -> Self {
        Self::with_source(source)
    }

    pub fn with_source(source: Arc<dyn mypikpak_core::search::SearchIndexSource>) -> Self {
        Self::with_source_and_diag(source, Arc::new(|_| {}))
    }

    /// LC-7: the same harness with the host's diagnostics sink observed.
    pub fn with_source_and_diag(
        source: Arc<dyn mypikpak_core::search::SearchIndexSource>,
        diag: Arc<dyn Fn(String) + Send + Sync>,
    ) -> Self {
        let wired = vec![
            (LOGIN_OPERATION, AdapterKind::Fake),
            ("drive.list.children", AdapterKind::Fake),
        ];
        let capability = Arc::new(CapabilityService::new(CATALOG, &wired).unwrap());
        let identity = Arc::new(Identity::default());
        let session = Arc::new(SessionService::new(
            "inc-test".into(),
            capability.clone(),
            Some(identity.clone()),
            identity.clone(),
        ));
        let store = Arc::new(MemStore::default());
        let clock = Arc::new(FakeClock::new(10_000));
        let service = Arc::new(
            SearchService::new(
                capability.clone(),
                session.clone(),
                Some(source),
                Some(store.clone()),
                None,
                clock.clone(),
            )
            .with_diag(diag),
        );
        Self {
            capability,
            identity,
            session,
            store,
            clock,
            service,
        }
    }

    pub async fn login(&self, account: &str) -> String {
        *self.identity.account.lock().unwrap() = account.into();
        let challenge = self.session.start_login().await.unwrap();
        self.session.run_login(&challenge.attempt_id).await;
        self.session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id
    }

    pub async fn wait_until_settled(&self, session_id: &str) -> SearchIndexPhase {
        wait_until_settled(&self.service, session_id).await
    }
}

/// Waits for the background build to settle and returns its final phase.
/// Activation/finalization runs on the blocking pool, so a fixed yield count
/// can expire before the builder task is woken under parallel test load; wait
/// on the authoritative status with a real-time safety deadline instead.
pub async fn wait_until_settled(
    service: &Arc<SearchService>,
    session_id: &str,
) -> SearchIndexPhase {
    let _ = service.status(session_id).unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let status = service.status(session_id).unwrap();
        if status.phase != SearchIndexPhase::Building {
            return status.phase;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for search build"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

#[derive(Default)]
pub struct StubDriveRemote {
    pub list_pages: Mutex<VecDeque<Result<DrivePage, DomainError>>>,
    pub facet_pages: Mutex<VecDeque<Result<DrivePage, DomainError>>>,
    pub get_result: Mutex<Option<Result<DriveEntryDetail, DomainError>>>,
    pub list_calls: AtomicUsize,
    pub facet_calls: AtomicUsize,
    pub get_calls: AtomicUsize,
    pub list_gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// BRW-B19a: per-call gates consumed in order before each list call returns.
    pub list_gates: Mutex<VecDeque<oneshot::Receiver<()>>>,
    pub facet_gate: Mutex<Option<oneshot::Receiver<()>>>,
}

impl DriveRemote for StubDriveRemote {
    fn list_directory<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.list_calls.fetch_add(1, Relaxed);
        let next = self
            .list_pages
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| {
                Ok(DrivePage {
                    items: Vec::new(),
                    next_cursor: None,
                })
            });
        let gate = self
            .list_gate
            .lock()
            .unwrap()
            .take()
            .or_else(|| self.list_gates.lock().unwrap().pop_front());
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            next
        })
    }

    fn list_facet<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a DriveFacetQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.facet_calls.fetch_add(1, Relaxed);
        let next = self
            .facet_pages
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| {
                Ok(DrivePage {
                    items: Vec::new(),
                    next_cursor: None,
                })
            });
        let gate = self.facet_gate.lock().unwrap().take();
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            next
        })
    }

    fn get_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        self.get_calls.fetch_add(1, Relaxed);
        let custom = self.get_result.lock().unwrap().take();
        let id = id.clone();
        Box::pin(async move {
            if let Some(res) = custom {
                return res;
            }
            Ok(DriveEntryDetail {
                entry: make_entry(&id.0, "found.txt", EntryKind::File, None),
                location_path: Vec::new(),
                created_at: None,
                folder_stats: None,
                add_source: None,
                source_link: None,
            })
        })
    }

    fn create_folder<'a>(
        &'a self,
        _: &'a AccountScope,
        _: Option<&'a EntryId>,
        name: &'a str,
    ) -> DriveFuture<'a, FolderCreateOutcome> {
        let name = name.to_owned();
        Box::pin(async move {
            Ok(FolderCreateOutcome::Created(make_entry(
                "new-folder",
                &name,
                EntryKind::Folder,
                Some("2026-11-24T01:00:00Z"),
            )))
        })
    }

    fn rename_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a EntryId,
        new_name: &'a str,
    ) -> DriveFuture<'a, RenameOutcome> {
        let id = id.clone();
        let new_name = new_name.to_owned();
        Box::pin(async move {
            Ok(RenameOutcome::Renamed(make_entry(
                &id.0,
                &new_name,
                EntryKind::File,
                Some("2026-11-24T02:00:00Z"),
            )))
        })
    }

    fn set_starred<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
        _: bool,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        let ids = ids.to_vec();
        Box::pin(async move {
            Ok(ids
                .into_iter()
                .map(|entry_id| BatchItemResult {
                    entry_id,
                    name: String::new(),
                    outcome: MutationOutcome::Succeeded,
                    final_name: None,
                    code: None,
                    receipt: None,
                })
                .collect())
        })
    }

    fn move_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        let ids = ids.to_vec();
        Box::pin(async move {
            Ok(ids
                .into_iter()
                .map(|entry_id| BatchItemResult {
                    entry_id,
                    name: String::new(),
                    outcome: MutationOutcome::Succeeded,
                    final_name: Some("moved-name.txt".into()),
                    code: None,
                    receipt: None,
                })
                .collect())
        })
    }

    fn copy_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        let ids = ids.to_vec();
        Box::pin(async move {
            Ok(ids
                .into_iter()
                .map(|entry_id| BatchItemResult {
                    entry_id,
                    name: String::new(),
                    outcome: MutationOutcome::Succeeded,
                    final_name: None,
                    code: None,
                    receipt: None,
                })
                .collect())
        })
    }
}

#[derive(Default)]
pub struct StubTrashRemote;

impl TrashRemote for StubTrashRemote {
    fn move_to_trash<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        let ids = ids.to_vec();
        Box::pin(async move {
            Ok(ids
                .into_iter()
                .map(|entry_id| BatchItemResult {
                    entry_id,
                    name: String::new(),
                    outcome: MutationOutcome::Succeeded,
                    final_name: None,
                    code: None,
                    receipt: None,
                })
                .collect())
        })
    }

    fn list_trash<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a TrashListQuery,
    ) -> TrashFuture<'a, TrashPage> {
        Box::pin(async {
            Ok(TrashPage {
                items: Vec::new(),
                next_cursor: None,
            })
        })
    }

    fn restore_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> TrashFuture<'a, RestoreOutcome> {
        let ids = ids.to_vec();
        Box::pin(async move {
            Ok(RestoreOutcome::Restored(
                ids.into_iter()
                    .map(|entry_id| BatchItemResult {
                        entry_id,
                        name: String::new(),
                        outcome: MutationOutcome::Succeeded,
                        final_name: None,
                        code: None,
                        receipt: None,
                    })
                    .collect(),
            ))
        })
    }

    fn delete_permanently<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        let ids = ids.to_vec();
        Box::pin(async move {
            Ok(ids
                .into_iter()
                .map(|entry_id| BatchItemResult {
                    entry_id,
                    name: String::new(),
                    outcome: MutationOutcome::Succeeded,
                    final_name: None,
                    code: None,
                    receipt: None,
                })
                .collect())
        })
    }

    fn empty_trash<'a>(&'a self, _: &'a AccountScope) -> TrashFuture<'a, EmptyOutcome> {
        Box::pin(async {
            Ok(EmptyOutcome {
                deleted_total_count: Some(1),
            })
        })
    }
}

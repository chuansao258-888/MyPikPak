//! BRW-B05a: the final page of an `lr1:` folder reconcile is re-checked before it
//! is written, and the write itself is serialized against a page-1 epoch bump.

mod search_common;

use mypikpak_core::drive::DriveRemote;
use mypikpak_core::search::{
    IndexPatch, IndexedEntry, IndexedRow, ObservedDriveRemote, SearchIndexSource, SearchIndexStore,
};
use mypikpak_domain::drive::{DrivePage, FilterCategory};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::search::{SearchCoverage, SearchFilter, SearchIndexPhase};
use mypikpak_domain::session::AccountScope;
use search_common::audit_a_remote::{Recorded, doc, drive_query, folder, listed, sorted_ids};
use search_common::incremental::{FakeClock, ProgrammableSource};
use search_common::session::Identity;
use search_common::store::MemStore;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering::Relaxed},
};
use std::time::Duration;

/// Records the folder reads and freezes the reconcile commit, so a concurrent
/// page-1 read can be observed waiting for the epoch guard the commit holds.
#[derive(Default)]
struct GatedStore {
    inner: MemStore,
    commit_entered: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    commit_release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    folder_reads: AtomicUsize,
}

impl GatedStore {
    fn arm(&self) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        *self.commit_entered.lock().unwrap() = Some(entered_tx);
        *self.commit_release.lock().unwrap() = Some(release_rx);
        (entered_rx, release_tx)
    }
}

impl SearchIndexStore for GatedStore {
    fn status(
        &self,
        account: &str,
    ) -> Result<mypikpak_core::search::IndexStatusRecord, DomainError> {
        self.inner.status(account)
    }

    fn begin_generation(&self, account: &str, started_at_ms: i64) -> Result<i64, DomainError> {
        self.inner.begin_generation(account, started_at_ms)
    }

    fn insert_batch(
        &self,
        account: &str,
        generation: i64,
        entries: &[IndexedEntry],
    ) -> Result<(), DomainError> {
        self.inner.insert_batch(account, generation, entries)
    }

    fn activate_generation(
        &self,
        account: &str,
        generation: i64,
        coverage: SearchCoverage,
        scanned_directories: u64,
        indexed_entries: u64,
        finished_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.inner.activate_generation(
            account,
            generation,
            coverage,
            scanned_directories,
            indexed_entries,
            finished_at_ms,
        )
    }

    fn fail_generation(
        &self,
        account: &str,
        generation: i64,
        error_code: &str,
        finished_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.inner
            .fail_generation(account, generation, error_code, finished_at_ms)
    }

    fn query_page(
        &self,
        account: &str,
        generation: i64,
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.inner
            .query_page(account, generation, folded_keyword, filter, after, limit)
    }

    fn history_list(&self, account: &str, limit: usize) -> Result<Vec<(String, i64)>, DomainError> {
        self.inner.history_list(account, limit)
    }

    fn history_record(
        &self,
        account: &str,
        folded_keyword: &str,
        keyword: &str,
        used_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.inner
            .history_record(account, folded_keyword, keyword, used_at_ms)
    }

    fn history_remove(&self, account: &str, folded_keyword: &str) -> Result<(), DomainError> {
        self.inner.history_remove(account, folded_keyword)
    }

    fn history_clear(&self, account: &str) -> Result<(), DomainError> {
        self.inner.history_clear(account)
    }

    fn children(
        &self,
        account: &str,
        parent_id: Option<&str>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.folder_reads.fetch_add(1, Relaxed);
        self.inner.children(account, parent_id)
    }

    fn entry(&self, account: &str, entry_id: &str) -> Result<Option<IndexedRow>, DomainError> {
        self.inner.entry(account, entry_id)
    }

    fn facet_entries(
        &self,
        account: &str,
        facet: mypikpak_domain::drive::DriveFacet,
        created_after_ms: Option<i64>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.inner.facet_entries(account, facet, created_after_ms)
    }

    fn folder_coverage(
        &self,
        account: &str,
        parent_id: Option<&str>,
    ) -> Result<mypikpak_core::search::FolderCoverage, DomainError> {
        self.inner.folder_coverage(account, parent_id)
    }

    fn mark_folder_coverage(
        &self,
        account: &str,
        parent_id: Option<&str>,
        complete: bool,
        last_reconciled_at_ms: Option<i64>,
    ) -> Result<(), DomainError> {
        self.inner
            .mark_folder_coverage(account, parent_id, complete, last_reconciled_at_ms)
    }

    fn recent_created_at_complete(&self, account: &str) -> Result<bool, DomainError> {
        self.inner.recent_created_at_complete(account)
    }

    fn apply_active_patches(
        &self,
        account: &str,
        patches: &[IndexPatch],
        new_sync_time: Option<&str>,
    ) -> Result<mypikpak_core::search::PatchOutcome, DomainError> {
        if patches
            .iter()
            .any(|patch| matches!(patch, IndexPatch::ReconcileParent { .. }))
            && let Some(entered) = self.commit_entered.lock().unwrap().take()
        {
            let _ = entered.send(());
            if let Some(receiver) = self.commit_release.lock().unwrap().take() {
                receiver
                    .recv_timeout(Duration::from_secs(5))
                    .expect("commit released or test aborted");
            }
        }
        self.inner
            .apply_active_patches(account, patches, new_sync_time)
    }
}

#[tokio::test]
async fn brw_b05a_superseded_on_final_page_does_not_overwrite_index() {
    use tokio::sync::oneshot;

    let account = "acc-b05a-final";
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed(folder("dir", "Videos"), None),
        listed(doc("doc-1", "notes.txt"), Some("dir")),
        listed(folder("sub", "Nested"), Some("dir")),
        listed(doc("deep-1", "deep.txt"), Some("sub")),
    ]);
    let h = search_common::incremental::Harness::new(source);
    let sid = h.login(account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    let inner = Arc::new(Recorded::default());
    // One final page that omits the locally indexed children: committing it
    // would delete the contents of a folder the view still shows.
    inner.queue_reconcile(DrivePage {
        items: vec![doc("new-child", "new.txt")],
        next_cursor: None,
    });
    let (release_tx, release_rx) = oneshot::channel();
    *inner.inner.list_gate.lock().unwrap() = Some(release_rx);
    let observed = Arc::new(ObservedDriveRemote::new(inner.clone(), h.service.clone()));
    let scope: AccountScope = account.to_owned();

    let first = observed
        .list_directory(&scope, &drive_query("dir", FilterCategory::All, None))
        .await
        .unwrap();
    let cursor = first.next_cursor.expect("lr1 reconcile cursor");
    let running = {
        let observed = Arc::clone(&observed);
        let account = scope.clone();
        tokio::spawn(async move {
            observed
                .list_directory(
                    &account,
                    &drive_query("dir", FilterCategory::All, Some(cursor)),
                )
                .await
        })
    };
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        inner.reconcile_calls.load(Relaxed),
        1,
        "waiting on the gate"
    );

    // Reopen the same folder while the final page is still in flight: this bumps
    // the scope epoch, so the crawl about to land is superseded.
    let reopen = observed
        .list_directory(&scope, &drive_query("dir", FilterCategory::All, None))
        .await
        .unwrap();
    assert!(reopen.next_cursor.is_some());

    drop(release_tx);
    let stale = running.await.expect("task").expect("reconcile read");

    assert_eq!(
        sorted_ids(&stale.items),
        vec!["doc-1".to_owned(), "sub".to_owned()],
        "BRW-B05a: a superseded crawl re-serves the current local rows"
    );
    assert!(stale.next_cursor.is_none());
    for id in ["doc-1", "sub", "deep-1"] {
        assert!(
            h.store.entry(account, id).unwrap().is_some(),
            "BRW-B05a: {id} must survive; the index stays as it was"
        );
    }
    assert!(
        h.store.entry(account, "new-child").unwrap().is_none(),
        "BRW-B05a: the stale page must not be written"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn brw_b05a_bump_during_commit_is_serialized() {
    use mypikpak_core::capability::{AdapterKind, CapabilityService};
    use mypikpak_core::search::SearchService;
    use mypikpak_core::session::{LOGIN_OPERATION, SessionService};

    const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");

    let account: AccountScope = "acc-b05a-commit".to_owned();
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed(folder("dir", "Videos"), None),
        listed(doc("doc-1", "notes.txt"), Some("dir")),
        listed(folder("sub", "Nested"), Some("dir")),
    ]);
    let store = Arc::new(GatedStore::default());
    let clock = Arc::new(FakeClock::new(10_000));
    let wired = vec![
        (LOGIN_OPERATION, AdapterKind::Fake),
        ("drive.list.children", AdapterKind::Fake),
    ];
    let capability = Arc::new(CapabilityService::new(CATALOG, &wired).unwrap());
    let identity = Arc::new(Identity::default());
    *identity.account.lock().unwrap() = account.to_string();
    let auth: Arc<dyn mypikpak_core::session::AuthRemote> = identity.clone();
    let credentials: Arc<dyn mypikpak_core::session::CredentialStore> = identity.clone();
    let session = Arc::new(SessionService::new(
        "audit-a".into(),
        Arc::clone(&capability),
        Some(auth),
        credentials,
    ));
    let service = Arc::new(SearchService::new(
        Arc::clone(&capability),
        Arc::clone(&session),
        Some(Arc::clone(&source) as Arc<dyn SearchIndexSource>),
        Some(Arc::clone(&store) as Arc<dyn SearchIndexStore>),
        None,
        clock,
    ));
    let attempt = session.start_login().await.unwrap();
    session.run_login(&attempt.attempt_id).await;
    let sid = session
        .restore_or_get_session()
        .await
        .unwrap()
        .session
        .unwrap()
        .session_id;
    for _ in 0..400 {
        if service.status(&sid).unwrap().phase != SearchIndexPhase::Building {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(
        service.status(&sid).unwrap().phase,
        SearchIndexPhase::Active
    );

    let inner = Arc::new(Recorded::default());
    inner.queue_reconcile(DrivePage {
        items: vec![doc("fresh-file", "fresh.txt")],
        next_cursor: None,
    });
    let observed = Arc::new(ObservedDriveRemote::new(
        Arc::clone(&inner) as Arc<dyn mypikpak_core::drive::DriveRemote>,
        Arc::clone(&service),
    ));

    let first = observed
        .list_directory(&account, &drive_query("dir", FilterCategory::All, None))
        .await
        .unwrap();
    let cursor = first.next_cursor.expect("lr1 reconcile cursor");

    let (entered, release_tx) = store.arm();
    let reconcile = {
        let observed = Arc::clone(&observed);
        let account = account.clone();
        tokio::spawn(async move {
            observed
                .list_directory(
                    &account,
                    &drive_query("dir", FilterCategory::All, Some(cursor)),
                )
                .await
        })
    };
    entered
        .recv_timeout(Duration::from_secs(5))
        .expect("the reconcile commit started");
    // Count from here: the commit's own pre-write diff read has already landed.
    let reads_at_commit = store.folder_reads.load(Relaxed);

    // While the commit runs, a reopen must wait for the epoch guard: it can
    // neither bump the epoch nor read the folder inside the write.
    let reopen = {
        let observed = Arc::clone(&observed);
        let account = account.clone();
        tokio::spawn(async move {
            observed
                .list_directory(&account, &drive_query("dir", FilterCategory::All, None))
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        !reconcile.is_finished(),
        "the reconcile commit is still held open"
    );
    assert!(
        !reopen.is_finished(),
        "BRW-B05a: a page-1 bump waits behind the commit guard"
    );
    assert_eq!(
        store.folder_reads.load(Relaxed),
        reads_at_commit,
        "BRW-B05a: the blocked reopen performed no local read at all"
    );

    let _ = release_tx.send(());
    let reconciled = reconcile.await.expect("task").expect("reconcile read");
    let reopened = tokio::time::timeout(Duration::from_secs(5), reopen)
        .await
        .expect("the reopen finishes")
        .expect("task")
        .expect("read");

    assert!(
        sorted_ids(&reconciled.items).contains(&"fresh-file".to_owned()),
        "the committing reconcile still returns its own page"
    );
    assert!(
        sorted_ids(&reopened.items).contains(&"fresh-file".to_owned()),
        "BRW-B05a: the bump lands after the commit, so the reopen reads it"
    );
}

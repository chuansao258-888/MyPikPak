#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::search::{
    AllPage, ChildPage, DriveChange, IndexedEntry, ListedEntry, SearchFuture, SearchIndexSource,
    SearchIndexStore, fold_name,
};
use mypikpak_domain::{
    drive::{EntryId, EntryKind},
    error::DomainError,
    search::SearchIndexPhase,
    session::AccountScope,
};
use search_common::incremental::{Harness, ProgrammableSource, make_entry};
use std::time::Duration;
use tokio::sync::oneshot;

async fn wait_for_sync_time(h: &Harness, account: &str, expected: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if h.store
            .active(account)
            .and_then(|active| active.sync_time)
            .as_deref()
            == Some(expected)
            && !h.service.l3_busy_for_test(account)
        {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "bounded sync_time wait timed out"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

fn change_page(id: &str, next: Option<&str>, sync: Option<&str>) -> AllPage {
    AllPage {
        items: vec![ListedEntry {
            entry: make_entry(id, &format!("{id}.txt"), EntryKind::File, None),
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        }],
        next_token: next.map(str::to_owned),
        sync_time: sync.map(str::to_owned),
        skipped_entries: 0,
    }
}

async fn drain(mut rx: tokio::sync::mpsc::Receiver<DriveChange>) -> usize {
    let mut count = 0;
    while rx.try_recv().is_ok() {
        count += 1;
    }
    count
}

/// PR-4 / D9b: L3 applies each page as it lands and releases the mutation gate
/// between pages (bounded gate hold), instead of one huge apply for the run.
#[tokio::test]
async fn l3_applies_per_page_and_releases_gate_between_pages() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("e1", "base.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source.clone());
    let sid = h.login("acc-gate").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let base_apply = h.store.apply_calls.load(Relaxed);
    let base_changes = source.changes_calls.load(Relaxed);

    // Three pages; the SECOND fetch parks on a gate so the test can probe the
    // mutation gate after the first page's apply has already released it.
    {
        let mut q = source.changes_queue.lock().unwrap();
        q.push_back(Ok(change_page(
            "g1",
            Some("t2"),
            Some("2026-07-01T00:00:00Z"),
        )));
        q.push_back(Ok(change_page(
            "g2",
            Some("t3"),
            Some("2026-07-02T00:00:00Z"),
        )));
        q.push_back(Ok(change_page("g3", None, Some("2026-07-03T00:00:00Z"))));
    }
    let (done_tx, done_rx) = oneshot::channel();
    let _ = done_tx.send(()); // gate for the first fetch: already released
    let (block_tx, block_rx) = oneshot::channel(); // gate for the second fetch
    source.changes_gates.lock().unwrap().push_back(done_rx);
    source.changes_gates.lock().unwrap().push_back(block_rx);

    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&"acc-gate".to_owned());

    // Park: the run has started the second fetch but not applied it. Page 1 is
    // applied on the blocking pool, so wait in real time, not a yield count.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while source.changes_calls.load(Relaxed) - base_changes < 2
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(
        source.changes_calls.load(Relaxed) - base_changes,
        2,
        "parked on the second fetch"
    );
    // Page 1 applied and its gate released while page 2 is being fetched.
    assert_eq!(
        h.store.apply_calls.load(Relaxed) - base_apply,
        1,
        "page 1 applied on its own"
    );
    assert!(
        h.service.try_lock_mutation_gate_for_test(),
        "the mutation gate must be free between pages (PR-4)"
    );

    let _ = block_tx.send(());
    wait_for_sync_time(&h, "acc-gate", "2026-07-03T00:00:00Z").await;
    // At least one apply per page (a single-apply implementation would be 1);
    // a trailing empty-watermark run may add one no-op apply.
    assert!(
        h.store.apply_calls.load(Relaxed) - base_apply >= 3,
        "one apply per page"
    );
    assert_eq!(
        h.store.active("acc-gate").unwrap().sync_time.as_deref(),
        Some("2026-07-03T00:00:00Z"),
        "watermark advanced per page to the last applied page's max"
    );
}

/// D9b: a run that errors after page k leaves the watermark at the max of the
/// pages <= k, and the next run resumes from there.
#[tokio::test]
async fn l3_interrupted_run_resumes_from_last_applied_page() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("e1", "base.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source.clone());
    let sid = h.login("acc-int").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    {
        let mut q = source.changes_queue.lock().unwrap();
        q.push_back(Ok(change_page(
            "i1",
            Some("t2"),
            Some("2026-06-01T00:00:00Z"),
        )));
        q.push_back(Ok(change_page(
            "i2",
            Some("t3"),
            Some("2026-06-02T00:00:00Z"),
        )));
        // Non-retryable error on the third page: the run aborts after two applies.
        q.push_back(Err(DomainError::UnsupportedCapability));
    }

    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&"acc-int".to_owned());
    wait_for_sync_time(&h, "acc-int", "2026-06-02T00:00:00Z").await;
    assert_eq!(
        h.store.apply_calls.load(Relaxed),
        2,
        "pages 1 and 2 applied"
    );
    assert_eq!(
        h.store.active("acc-int").unwrap().sync_time.as_deref(),
        Some("2026-06-02T00:00:00Z"),
        "failure after page 2 keeps the watermark at the max of pages <= 2"
    );

    // Next run must start from the last applied page's watermark.
    source.changes_sync_times.lock().unwrap().clear();
    source
        .changes_queue
        .lock()
        .unwrap()
        .push_back(Ok(change_page("i3", None, Some("2026-08-01T00:00:00Z"))));
    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&"acc-int".to_owned());
    wait_for_sync_time(&h, "acc-int", "2026-08-01T00:00:00Z").await;
    assert_eq!(
        source
            .changes_sync_times
            .lock()
            .unwrap()
            .first()
            .map(String::as_str),
        Some("2026-06-02T00:00:00Z"),
        "the next run queries changes since the last applied page's watermark"
    );
    assert_eq!(
        h.store.active("acc-int").unwrap().sync_time.as_deref(),
        Some("2026-08-01T00:00:00Z")
    );
}

/// PR-3: within one L3 run the drive-change publish is coalesced — 30 pages in
/// well under 2 s produce at most two publishes, while the watermark still
/// advances per page.
#[tokio::test]
async fn l3_per_page_apply_coalesces_invalidation() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("e1", "base.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source.clone());
    let sid = h.login("acc-coal").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let base_apply = h.store.apply_calls.load(Relaxed);

    {
        let mut q = source.changes_queue.lock().unwrap();
        for i in 0..30u32 {
            let token = if i < 29 {
                Some(format!("tok-{i}"))
            } else {
                None
            };
            let sync = format!("2026-02-01T00:00:{i:02}Z");
            let page = change_page(&format!("c{i}"), token.as_deref(), Some(sync.as_str()));
            q.push_back(Ok(page));
        }
    }
    // The gate must not advance the monotonic clock between pages, so the 2 s
    // window never elapses mid-run and the coalescer fires only once after the
    // last page.
    let rx = h.service.subscribe_drive_changes();
    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&"acc-coal".to_owned());
    wait_for_sync_time(&h, "acc-coal", "2026-02-01T00:00:29Z").await;

    let changes = drain(rx).await;
    let applied = h.store.apply_calls.load(Relaxed) - base_apply;
    assert!(
        changes <= 2,
        "30 fast pages must coalesce to <= 2 drive changes, got {changes}"
    );
    assert!(applied >= 30, "applied per page");
    assert_eq!(
        h.store.active("acc-coal").unwrap().sync_time.as_deref(),
        Some("2026-02-01T00:00:29Z"),
        "watermark advanced per page to the last (greatest) sync_time"
    );
}

// ------------------------------------------------------------------ build

struct MaxBuildSource {
    list_all_calls: AtomicUsize,
    changes_calls: AtomicUsize,
}

impl MaxBuildSource {
    fn page(id: &str, name: &str, sync: &str, next: Option<&str>) -> AllPage {
        AllPage {
            items: vec![ListedEntry {
                entry: make_entry(id, name, EntryKind::File, Some("2026-01-01T00:00:00Z")),
                parent_id: None,
                created_at: Some("2026-01-01T00:00:00Z".into()),
                shared: false,
                uploaded: false,
                trashed: false,
            }],
            next_token: next.map(str::to_owned),
            sync_time: Some(sync.to_owned()),
            skipped_entries: 0,
        }
    }
}

impl SearchIndexSource for MaxBuildSource {
    fn list_children<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _parent: Option<&'a EntryId>,
        _cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage> {
        Box::pin(async {
            Ok(ChildPage {
                items: Vec::new(),
                next_cursor: None,
            })
        })
    }

    fn list_all<'a>(
        &'a self,
        _scope: &'a AccountScope,
        page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        self.list_all_calls.fetch_add(1, Relaxed);
        let page = match page_token {
            None => Self::page("b1", "b1.txt", "2026-06-01T00:00:00Z", Some("t2")),
            Some("t2") => Self::page("b2", "b2.txt", "2026-05-31T20:00:00-08:00", Some("t3")),
            Some("t3") => Self::page("b3", "b3.txt", "2026-05-01T00:00:00Z", None),
            _ => AllPage {
                items: Vec::new(),
                next_token: None,
                sync_time: None,
                skipped_entries: 0,
            },
        };
        Box::pin(async move { Ok(page) })
    }

    fn list_changes_since<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _sync_time: &'a str,
        _page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        self.changes_calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            Ok(AllPage {
                items: Vec::new(),
                next_token: None,
                sync_time: None,
                skipped_entries: 0,
            })
        })
    }
}

/// PR-2 / PR-7: a fresh full build activates the MAX page sync_time (D9c), not
/// the first page's, even when the maximum string sorts earlier.
#[tokio::test]
async fn full_build_watermark_is_max_page_sync_time() {
    let source = Arc::new(MaxBuildSource {
        list_all_calls: AtomicUsize::new(0),
        changes_calls: AtomicUsize::new(0),
    });
    let h = Harness::with_source(source.clone());
    let sid = h.login("acc-build-max").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    assert_eq!(
        source.list_all_calls.load(Relaxed),
        3,
        "three build pages were committed"
    );
    assert_eq!(
        source.changes_calls.load(Relaxed),
        0,
        "a fresh (non-resumed) build runs no L3 catch-up"
    );
    assert_eq!(
        h.store
            .active("acc-build-max")
            .unwrap()
            .sync_time
            .as_deref(),
        Some("2026-05-31T20:00:00-08:00"),
        "activation watermark must be the greatest parsed instant (2026-06-01T04:00Z)"
    );
}

// --------------------------------------------------------------- catchup

struct CatchupMaxSource {
    changes_pages: Mutex<VecDeque<(Option<String>, Option<String>)>>,
}

impl SearchIndexSource for CatchupMaxSource {
    fn list_children<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _parent: Option<&'a EntryId>,
        _cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage> {
        Box::pin(async {
            Ok(ChildPage {
                items: Vec::new(),
                next_cursor: None,
            })
        })
    }

    fn list_all<'a>(
        &'a self,
        _scope: &'a AccountScope,
        page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        let page = match page_token {
            Some("tok-2") => AllPage {
                items: vec![ListedEntry {
                    entry: make_entry("r2", "r2.txt", EntryKind::File, None),
                    parent_id: None,
                    created_at: None,
                    shared: false,
                    uploaded: false,
                    trashed: false,
                }],
                next_token: None,
                sync_time: Some("2026-01-02T00:00:00Z".into()),
                skipped_entries: 0,
            },
            _ => AllPage {
                items: Vec::new(),
                next_token: None,
                sync_time: Some("2026-01-02T00:00:00Z".into()),
                skipped_entries: 0,
            },
        };
        Box::pin(async move { Ok(page) })
    }

    fn list_changes_since<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _sync_time: &'a str,
        _page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        let (next, sync) = self
            .changes_pages
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or((None, None));
        Box::pin(async move {
            Ok(AllPage {
                items: Vec::new(),
                next_token: next,
                sync_time: sync,
                skipped_entries: 0,
            })
        })
    }
}

/// PR-1 / PR-7: a resumed build's L3 catch-up activates the MAX catch-up page
/// sync_time (D9c), keeping the greatest instant's original string.
#[tokio::test]
async fn resume_catchup_watermark_is_max_page_sync_time() {
    let source = Arc::new(CatchupMaxSource {
        changes_pages: Mutex::new(VecDeque::from([
            // First catch-up page is the greatest instant (2026-01-06T02:00Z),
            // even though its string sorts after the second page's — proves the
            // parsed instant decides, not the string or page order.
            (
                Some("cx".to_owned()),
                Some("2026-01-05T18:00:00-08:00".to_owned()),
            ),
            (None, Some("2026-01-06T00:00:00Z".to_owned())),
        ])),
    });
    let h = Harness::with_source(source.clone());
    let sid = h.login("acc-catchup-max").await;

    // Seed an interrupted page-1 build resumed from tok-2.
    let g1 = h.store.begin_generation("acc-catchup-max", 10).unwrap();
    h.store
        .commit_build_page(
            "acc-catchup-max",
            g1,
            &[IndexedEntry {
                width: None,
                height: None,
                entry_id: "r1".into(),
                parent_id: None,
                display_name: "seed".into(),
                folded_name: fold_name("seed"),
                entry_kind: EntryKind::File,
                category: mypikpak_domain::drive::EntryCategory::Doc,
                size_bytes: Some(1),
                content_hash: None,
                modified_at_ms: Some(100),
                created_at_ms: Some(90),
                starred: false,
                shared: Some(false),
                uploaded: Some(false),
            }],
            Some("tok-2"),
            Some("2026-01-01T00:00:00Z"),
            1,
            1,
        )
        .unwrap();

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    h.service.on_sign_in(&sid);
    while h.service.status(&sid).unwrap().phase != SearchIndexPhase::Active {
        assert!(
            tokio::time::Instant::now() < deadline,
            "resumed build did not settle"
        );
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }

    assert_eq!(
        h.store
            .active("acc-catchup-max")
            .unwrap()
            .sync_time
            .as_deref(),
        Some("2026-01-05T18:00:00-08:00"),
        "catch-up activation must use the greatest catch-up page instant (D9c)"
    );
}

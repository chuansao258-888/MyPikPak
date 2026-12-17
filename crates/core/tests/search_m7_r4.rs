#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use std::sync::{Arc, Mutex};

use mypikpak_core::search::{
    AllPage, ChildPage, IndexedEntry, ListedEntry, SearchFuture, SearchIndexSource,
    SearchIndexStore, SearchService, fold_name,
};
use mypikpak_domain::{drive::EntryKind, search::SearchIndexPhase, session::AccountScope};
use search_common::incremental::{Harness, make_entry};

struct PagedResumeSource {
    tokens_seen: Mutex<Vec<Option<String>>>,
    skipped_on_first_page: u64,
}

impl SearchIndexSource for PagedResumeSource {
    fn list_children<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _parent: Option<&'a mypikpak_domain::drive::EntryId>,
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
        self.tokens_seen
            .lock()
            .unwrap()
            .push(page_token.map(str::to_owned));
        let skipped = if page_token.is_none() {
            self.skipped_on_first_page
        } else {
            0
        };
        let page = match page_token {
            None => AllPage {
                items: vec![ListedEntry {
                    entry: make_entry(
                        "p1",
                        "第一页文件",
                        EntryKind::File,
                        Some("2026-11-20T00:00:00Z"),
                    ),
                    parent_id: None,
                    created_at: Some("2026-11-20T00:00:00Z".into()),
                    shared: false,
                    uploaded: false,
                    trashed: false,
                }],
                next_token: Some("tok-2".into()),
                sync_time: Some("2026-01-01T00:00:00Z".into()),
                skipped_entries: skipped,
            },
            Some("tok-2") => AllPage {
                items: vec![ListedEntry {
                    entry: make_entry(
                        "p2",
                        "第二页文件",
                        EntryKind::File,
                        Some("2026-11-21T00:00:00Z"),
                    ),
                    parent_id: None,
                    created_at: Some("2026-11-21T00:00:00Z".into()),
                    shared: false,
                    uploaded: false,
                    trashed: false,
                }],
                next_token: None,
                sync_time: Some("2026-01-02T00:00:00Z".into()),
                skipped_entries: 0,
            },
            Some(_) => AllPage {
                items: Vec::new(),
                next_token: None,
                sync_time: None,
                skipped_entries: 0,
            },
        };
        Box::pin(async move { Ok(page) })
    }
}

#[tokio::test]
async fn resume_from_persisted_page_token_after_simulated_restart_keeps_counters() {
    let source = Arc::new(PagedResumeSource {
        tokens_seen: Mutex::new(Vec::new()),
        skipped_on_first_page: 0,
    });
    let h = Harness::with_source(source.clone());
    let sid = h.login("acc-resume").await;

    // Simulate an interrupted generation persisted on disk from page 1.
    let g1 = h.store.begin_generation("acc-resume", 10).unwrap();
    h.store
        .commit_build_page(
            "acc-resume",
            g1,
            &[IndexedEntry {
                width: None,
                height: None,
                entry_id: "p1".into(),
                parent_id: None,
                display_name: "第一页文件".into(),
                folded_name: fold_name("第一页文件"),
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
            7,
            1,
        )
        .unwrap();

    // New SearchService instance after restart resumes from `tok-2` and keeps counters.
    let restarted = Arc::new(SearchService::new(
        h.capability.clone(),
        h.session.clone(),
        Some(source.clone()),
        Some(h.store.clone()),
        None,
        h.clock.clone(),
    ));
    restarted.on_sign_in(&sid);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    while restarted.clone().status(&sid).unwrap().phase != SearchIndexPhase::Active {
        assert!(
            tokio::time::Instant::now() < deadline,
            "resumed build did not settle"
        );
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }

    let status = restarted.clone().status(&sid).unwrap();
    assert_eq!(status.phase, SearchIndexPhase::Active);
    assert_eq!(status.generation, Some(g1));
    assert_eq!(status.scanned_directories, 7);
    assert_eq!(status.indexed_entries, 2);
    assert_eq!(
        *source.tokens_seen.lock().unwrap(),
        vec![Some("tok-2".to_owned())],
        "resumed build must continue at tok-2 without re-fetching page 1"
    );
    // S9 / PR-7: the build watermark is the MAX page sync_time (D9c), not the
    // first page's; the resumed page carries the later instant, so it wins.
    assert_eq!(
        h.store.active("acc-resume").unwrap().sync_time.as_deref(),
        Some("2026-01-02T00:00:00Z")
    );
}

#[tokio::test]
async fn bad_record_skipped_and_counted_page_still_committed() {
    let source = Arc::new(PagedResumeSource {
        tokens_seen: Mutex::new(Vec::new()),
        skipped_on_first_page: 2,
    });
    let h = Harness::with_source(source);
    let sid = h.login("acc-skip").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    assert_eq!(h.service.skipped_entries_for_account("acc-skip"), 2);
    let page = h.service.query(&sid, "文件", None, None).await.unwrap();
    assert_eq!(page.hits.len(), 2);
}

struct CatchupResumeSource {
    changes_sync_times_seen: Mutex<Vec<String>>,
}

impl SearchIndexSource for CatchupResumeSource {
    fn list_children<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _parent: Option<&'a mypikpak_domain::drive::EntryId>,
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
                    entry: make_entry(
                        "p2",
                        "恢复第二页",
                        EntryKind::File,
                        Some("2026-11-21T00:00:00Z"),
                    ),
                    parent_id: None,
                    created_at: Some("2026-11-21T00:00:00Z".into()),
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
                sync_time: Some("2026-01-01T00:00:00Z".into()),
                skipped_entries: 0,
            },
        };
        Box::pin(async move { Ok(page) })
    }

    fn list_changes_since<'a>(
        &'a self,
        _scope: &'a AccountScope,
        sync_time: &'a str,
        _page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        self.changes_sync_times_seen
            .lock()
            .unwrap()
            .push(sync_time.to_owned());
        Box::pin(async move {
            Ok(AllPage {
                items: vec![ListedEntry {
                    entry: make_entry(
                        "offline-added",
                        "离线新增文件",
                        EntryKind::File,
                        Some("2026-11-22T00:00:00Z"),
                    ),
                    parent_id: None,
                    created_at: Some("2026-11-22T00:00:00Z".into()),
                    shared: false,
                    uploaded: false,
                    trashed: false,
                }],
                next_token: None,
                sync_time: Some("2026-01-03T00:00:00Z".into()),
                skipped_entries: 0,
            })
        })
    }
}

#[tokio::test]
async fn resume_keeps_initial_sync_time_and_runs_l3_catchup_before_activation() {
    let source = Arc::new(CatchupResumeSource {
        changes_sync_times_seen: Mutex::new(Vec::new()),
    });
    let h = Harness::with_source(source.clone());
    let sid = h.login("acc-catchup").await;

    // Seed an interrupted page-1 build with initial `sync_time`.
    let g1 = h.store.begin_generation("acc-catchup", 10).unwrap();
    h.store
        .commit_build_page(
            "acc-catchup",
            g1,
            &[IndexedEntry {
                width: None,
                height: None,
                entry_id: "p1".into(),
                parent_id: None,
                display_name: "第一页保留".into(),
                folded_name: fold_name("第一页保留"),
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

    h.service.clone().on_sign_in(&sid);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    while h.service.clone().status(&sid).unwrap().phase != SearchIndexPhase::Active {
        assert!(
            tokio::time::Instant::now() < deadline,
            "resumed build did not settle"
        );
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }

    // S9 / PR-7: the resumed build tracks the MAX page sync_time (D9c) and runs
    // L3 catch-up from that freshest watermark (the build page's "2026-01-02"),
    // never regressing to the persisted page-1 seed.
    assert_eq!(
        *source.changes_sync_times_seen.lock().unwrap(),
        vec!["2026-01-02T00:00:00Z".to_owned()],
        "resumed build must run L3 catch-up from the D9c watermark before activation"
    );
    let active = h.store.active("acc-catchup").unwrap();
    // Catch-up's own MAX page sync_time (later still) wins at activation.
    assert_eq!(active.sync_time.as_deref(), Some("2026-01-03T00:00:00Z"));

    let offline_page = h.service.query(&sid, "离线新增", None, None).await.unwrap();
    assert_eq!(offline_page.hits.len(), 1);
    assert_eq!(offline_page.hits[0].entry.id, "offline-added");
    let p2_page = h
        .service
        .query(&sid, "恢复第二页", None, None)
        .await
        .unwrap();
    assert_eq!(p2_page.hits.len(), 1);
}

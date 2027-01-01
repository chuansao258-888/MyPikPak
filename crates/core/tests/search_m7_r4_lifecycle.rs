#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use mypikpak_core::{
    search::{
        AllPage, ChildPage, FOCUS_L3_THROTTLE_MS, GenerationState, IndexPatch, IndexedEntry,
        ListedEntry, SearchFuture, SearchIndexSource, SearchIndexStore, fold_name,
    },
    session::LogoutInput,
};
use mypikpak_domain::{
    drive::EntryKind,
    search::{CoverageCompleteness, CoverageSource, SearchIndexPhase},
    session::AccountScope,
};
use search_common::incremental::{Harness, ProgrammableSource, make_entry};

#[tokio::test]
async fn search_over_building_generation_and_l2_without_active_generation() {
    let source = Arc::new(ProgrammableSource::default());
    let h = Harness::with_source(source);
    let sid = h.login("acc-l2").await;

    // Seed a building generation in the store (no active generation yet).
    let g1 = h.store.begin_generation("acc-l2", 10).unwrap();
    h.store
        .commit_build_page(
            "acc-l2",
            g1,
            &[
                IndexedEntry {
                    width: None,
                    height: None,
                    entry_id: "b1".into(),
                    parent_id: None,
                    display_name: "海边构建中".into(),
                    folded_name: fold_name("海边构建中"),
                    entry_kind: EntryKind::File,
                    category: mypikpak_domain::drive::EntryCategory::Video,
                    size_bytes: Some(10),
                    content_hash: None,
                    modified_at_ms: Some(200),
                    created_at_ms: Some(190),
                    starred: false,
                    shared: Some(false),
                    uploaded: Some(false),
                },
                IndexedEntry {
                    width: None,
                    height: None,
                    entry_id: "dup".into(),
                    parent_id: None,
                    display_name: "海边构建胜出".into(),
                    folded_name: fold_name("海边构建胜出"),
                    entry_kind: EntryKind::File,
                    category: mypikpak_domain::drive::EntryCategory::Video,
                    size_bytes: Some(10),
                    content_hash: None,
                    modified_at_ms: Some(300),
                    created_at_ms: Some(290),
                    starred: false,
                    shared: Some(false),
                    uploaded: Some(false),
                },
            ],
            Some("tok-next"),
            Some("sync-1"),
            1,
            2,
        )
        .unwrap();

    // Record L2 browsing entries (including a duplicate entry_id "dup" and a unique "l2-only").
    h.service.apply_changes(
        &"acc-l2".to_owned(),
        vec![IndexPatch::ReconcileParent {
            parent_id: None,
            entries: vec![
                IndexedEntry {
                    width: None,
                    height: None,
                    entry_id: "dup".into(),
                    parent_id: None,
                    display_name: "海边L2旧名".into(),
                    folded_name: fold_name("海边L2旧名"),
                    entry_kind: EntryKind::File,
                    category: mypikpak_domain::drive::EntryCategory::Video,
                    size_bytes: Some(10),
                    content_hash: None,
                    modified_at_ms: Some(100),
                    created_at_ms: Some(90),
                    starred: false,
                    shared: None,
                    uploaded: None,
                },
                IndexedEntry {
                    width: None,
                    height: None,
                    entry_id: "l2-only".into(),
                    parent_id: None,
                    display_name: "海边浏览发现".into(),
                    folded_name: fold_name("海边浏览发现"),
                    entry_kind: EntryKind::File,
                    category: mypikpak_domain::drive::EntryCategory::Image,
                    size_bytes: Some(5),
                    content_hash: None,
                    modified_at_ms: Some(250),
                    created_at_ms: Some(240),
                    starred: false,
                    shared: None,
                    uploaded: None,
                },
            ],
        }],
    );

    let page = h.service.query(&sid, "海边", None, None).await.unwrap();
    assert_eq!(page.coverage.source, CoverageSource::Local);
    assert_eq!(page.coverage.completeness, CoverageCompleteness::Partial);
    let names: Vec<(&str, &str)> = page
        .hits
        .iter()
        .map(|hit| (hit.entry.id.as_str(), hit.entry.name.as_str()))
        .collect();
    assert_eq!(
        names,
        vec![("l2-only", "海边浏览发现"), ("dup", "海边L2旧名"),]
    );
}

/// The read runs on a thread of its own: waits until `wanted` calls were made, at
/// most 5 s, and then gives one too many the time to show.
async fn settled_calls(source: &ProgrammableSource, wanted: usize) -> usize {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while source.changes_calls.load(Relaxed) < wanted && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    source.changes_calls.load(Relaxed)
}

#[tokio::test]
async fn focus_trigger_uses_shared_one_second_throttle_with_injected_clock() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("f1", "seed.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::with_source(source.clone());
    let sid = h.login("acc-focus").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }

    let baseline_calls = source.changes_calls.load(Relaxed);

    // Focus triggers immediately when the shared throttle is clear. The host
    // entry point resolves the *current* session itself (regression: it used to
    // wait for the next session commit and needed an ambient Tokio reactor).
    h.clock.advance(10 * 60 * 1000);
    h.service.on_app_focused().await;
    let calls = settled_calls(&source, baseline_calls + 1).await;
    assert_eq!(calls, baseline_calls + 1);

    // Another focus is delayed by the shared one-second throttle.
    h.service.on_app_focused_for_session(&sid);
    let calls = settled_calls(&source, baseline_calls + 2).await;
    assert_eq!(calls, baseline_calls + 2);
    assert!(
        h.clock
            .sleeps
            .lock()
            .unwrap()
            .contains(&(FOCUS_L3_THROTTLE_MS as u32))
    );

    // Once one second elapsed, a new focus can run once more.
    h.clock.advance(FOCUS_L3_THROTTLE_MS);
    h.service.on_app_focused_for_session(&sid);
    let calls = settled_calls(&source, baseline_calls + 3).await;
    assert_eq!(calls, baseline_calls + 3);

    // Unused AtomicUsize warning guard if needed.
    let _ = AtomicUsize::new(0);
    let _ = GenerationState::Active;
}

#[tokio::test]
async fn l1_and_l2_patches_land_in_building_generation_without_active() {
    let source = Arc::new(ProgrammableSource::default());
    let h = Harness::with_source(source);
    let _sid = h.login("acc-patch-building").await;

    let g1 = h.store.begin_generation("acc-patch-building", 10).unwrap();
    assert!(h.store.active("acc-patch-building").is_none());

    let l1_entry = IndexedEntry {
        width: None,
        height: None,
        entry_id: "l1-item".into(),
        parent_id: None,
        display_name: "写入穿透文档".into(),
        folded_name: fold_name("写入穿透文档"),
        entry_kind: EntryKind::File,
        category: mypikpak_domain::drive::EntryCategory::Doc,
        size_bytes: Some(10),
        content_hash: None,
        modified_at_ms: Some(500),
        created_at_ms: Some(490),
        starred: false,
        shared: Some(false),
        uploaded: Some(true),
    };
    let l2_entry = IndexedEntry {
        width: None,
        height: None,
        entry_id: "l2-item".into(),
        parent_id: Some("folder-1".into()),
        display_name: "浏览发现视频".into(),
        folded_name: fold_name("浏览发现视频"),
        entry_kind: EntryKind::File,
        category: mypikpak_domain::drive::EntryCategory::Video,
        size_bytes: Some(20),
        content_hash: None,
        modified_at_ms: Some(600),
        created_at_ms: Some(590),
        starred: false,
        shared: None,
        uploaded: None,
    };

    let outcome = h.service.apply_changes(
        &"acc-patch-building".to_owned(),
        vec![
            IndexPatch::Upsert(l1_entry),
            IndexPatch::ReconcileParent {
                parent_id: Some("folder-1".into()),
                entries: vec![l2_entry],
            },
        ],
    );
    assert!(outcome.applied);

    let l1_rows = h
        .store
        .query_page("acc-patch-building", g1, "写入穿透", None, None, 10)
        .unwrap();
    assert_eq!(l1_rows.len(), 1);
    assert_eq!(l1_rows[0].entry_id, "l1-item");

    let l2_rows = h
        .store
        .query_page("acc-patch-building", g1, "浏览发现", None, None, 10)
        .unwrap();
    assert_eq!(l2_rows.len(), 1);
    assert_eq!(l2_rows[0].entry_id, "l2-item");
}

struct FailThenSucceedSource {
    calls: AtomicUsize,
    fail_until_call: usize,
}

impl SearchIndexSource for FailThenSucceedSource {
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
        _page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        let call = self.calls.fetch_add(1, Relaxed) + 1;
        let fail = call <= self.fail_until_call;
        Box::pin(async move {
            if fail {
                Err(mypikpak_domain::error::DomainError::NetworkFailed)
            } else {
                Ok(AllPage {
                    items: vec![ListedEntry {
                        entry: make_entry("ok-1", "重试成功.txt", EntryKind::File, None),
                        parent_id: None,
                        created_at: None,
                        shared: false,
                        uploaded: false,
                        trashed: false,
                    }],
                    next_token: None,
                    sync_time: Some("sync-ok".into()),
                    skipped_entries: 0,
                })
            }
        })
    }
}

#[tokio::test]
async fn failed_generation_with_non_interrupted_error_retried_once_per_sign_in() {
    let source = Arc::new(FailThenSucceedSource {
        calls: AtomicUsize::new(0),
        fail_until_call: 1,
    });
    let h = Harness::with_source(source.clone());
    let sid1 = h.login("acc-retry").await;

    // Seed a failed generation with a non-interrupted error.
    let g1 = h.store.begin_generation("acc-retry", 10).unwrap();
    h.store
        .fail_generation("acc-retry", g1, "network_failed", 20)
        .unwrap();

    // First sign-in retries the failed generation once (and fails because call #1 fails).
    h.service.clone().on_sign_in(&sid1);
    // BA-10: the failed-generation bookkeeping waits on the blocking pool, so
    // wait on a bounded real clock instead of a fixed yield count.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !(source.calls.load(Relaxed) == 1
        && h.service.clone().status(&sid1).unwrap().phase == SearchIndexPhase::Failed)
    {
        assert!(
            tokio::time::Instant::now() < deadline,
            "failed generation did not settle"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(source.calls.load(Relaxed), 1);

    // Repeating on_sign_in or status in the same sign-in does NOT retry again.
    h.service.clone().on_sign_in(&sid1);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(source.calls.load(Relaxed), 1);

    // Next sign-in (new session) retries once and succeeds.
    h.session
        .logout(LogoutInput {
            expected_session_id: Some(sid1),
            ..Default::default()
        })
        .await
        .unwrap();
    let sid2 = h.login("acc-retry").await;
    h.service.clone().on_sign_in(&sid2);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while h.service.clone().status(&sid2).unwrap().phase != SearchIndexPhase::Active {
        assert!(
            tokio::time::Instant::now() < deadline,
            "retried generation did not settle"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(source.calls.load(Relaxed), 2);
    assert_eq!(
        h.service.clone().status(&sid2).unwrap().phase,
        SearchIndexPhase::Active
    );
}

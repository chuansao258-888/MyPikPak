#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

use mypikpak_core::{
    search::{
        AllPage, ChildPage, IndexedEntry, ListedEntry, SearchFuture, SearchIndexSource,
        SearchIndexStore, fold_name,
    },
    session::LogoutInput,
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    search::{
        CoverageCompleteness, CoverageReason, CoverageSource, SearchCoverage, SearchIndexPhase,
    },
    session::AccountScope,
};
use search_common::incremental::{Harness, make_entry};
use tokio::sync::{Mutex, Notify};

struct GatedSource {
    calls: AtomicUsize,
    gate_first_call: bool,
    started: Notify,
    release: Notify,
    entries: Mutex<Vec<ListedEntry>>,
}

impl GatedSource {
    fn new(gate_first_call: bool, entries: Vec<ListedEntry>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            gate_first_call,
            started: Notify::new(),
            release: Notify::new(),
            entries: Mutex::new(entries),
        }
    }
}

impl SearchIndexSource for GatedSource {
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
        Box::pin(async move {
            let call_num = self.calls.fetch_add(1, Relaxed);
            if self.gate_first_call && call_num == 0 {
                self.started.notify_one();
                self.release.notified().await;
            }
            let items = self.entries.lock().await.clone();
            Ok(AllPage {
                items,
                next_token: None,
                sync_time: Some("sync-new".into()),
                skipped_entries: 0,
            })
        })
    }
}

fn indexed_entry(id: &str, name: &str, created_at_ms: Option<i64>) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: None,
        display_name: name.into(),
        folded_name: fold_name(name),
        entry_kind: EntryKind::File,
        category: EntryCategory::Other,
        size_bytes: Some(10),
        content_hash: None,
        modified_at_ms: Some(100),
        created_at_ms,
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    }
}

fn listed_entry(id: &str, name: &str, created_at: Option<&str>) -> ListedEntry {
    ListedEntry {
        entry: make_entry(id, name, EntryKind::File, Some("2026-11-28T00:00:00Z")),
        parent_id: None,
        created_at: created_at.map(str::to_owned),
        shared: false,
        uploaded: false,
        trashed: false,
    }
}

fn seed_active(
    h: &Harness,
    account: &str,
    entries: &[IndexedEntry],
    coverage: SearchCoverage,
) -> i64 {
    let g = h.store.begin_generation(account, 10).unwrap();
    h.store.insert_batch(account, g, entries).unwrap();
    h.store
        .activate_generation_with_sync(
            account,
            g,
            coverage,
            1,
            entries.len() as u64,
            20,
            Some("sync-old"),
            20,
            &[],
        )
        .unwrap();
    g
}

#[tokio::test]
async fn partial_limit_under_entry_limit_triggers_one_rebuild_while_old_answers_queries() {
    let source = Arc::new(GatedSource::new(
        true,
        vec![listed_entry(
            "new-1",
            "report-new.txt",
            Some("2026-11-28T00:00:00Z"),
        )],
    ));
    let h = Harness::with_source(source.clone());
    h.service.set_entry_limit_for_test(100);
    let sid = h.login("acc-partial").await;

    seed_active(
        &h,
        "acc-partial",
        &[indexed_entry("old-1", "report-old.txt", Some(100))],
        SearchCoverage {
            source: CoverageSource::Local,
            completeness: CoverageCompleteness::Partial,
            reason: Some(CoverageReason::Limit),
        },
    );

    // Calling on_sign_in twice in the same sign-in triggers exactly one rebuild.
    h.service.clone().on_sign_in(&sid);
    h.service.clone().on_sign_in(&sid);
    source.started.notified().await;
    assert_eq!(source.calls.load(Relaxed), 1);

    // While the new generation is building, the old generation keeps answering queries.
    let mid = h.service.query(&sid, "report", None, None).await.unwrap();
    assert_eq!(mid.hits.len(), 1);
    assert_eq!(mid.hits[0].entry.id, "old-1");

    source.release.notify_one();
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let after = h.service.query(&sid, "report", None, None).await.unwrap();
    assert_eq!(after.hits.len(), 1);
    assert_eq!(after.hits[0].entry.id, "new-1");
    assert_eq!(after.coverage.completeness, CoverageCompleteness::Complete);

    // Once complete, a new sign-in does not trigger another rebuild.
    h.session
        .logout(LogoutInput {
            expected_session_id: Some(sid),
            ..Default::default()
        })
        .await
        .unwrap();
    let sid2 = h.login("acc-partial").await;
    h.service.clone().on_sign_in(&sid2);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(source.calls.load(Relaxed), 1);
}

#[tokio::test]
async fn complete_generation_does_not_trigger_rebuild_on_sign_in() {
    let source = Arc::new(GatedSource::new(
        false,
        vec![listed_entry(
            "new-1",
            "doc.txt",
            Some("2026-11-28T00:00:00Z"),
        )],
    ));
    let h = Harness::with_source(source.clone());
    let sid = h.login("acc-complete").await;
    seed_active(
        &h,
        "acc-complete",
        &[indexed_entry("old-1", "doc.txt", Some(100))],
        SearchCoverage {
            source: CoverageSource::Local,
            completeness: CoverageCompleteness::Complete,
            reason: None,
        },
    );

    h.service.clone().on_sign_in(&sid);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(source.calls.load(Relaxed), 0);
}

#[tokio::test]
async fn pre_0008_generation_missing_created_at_triggers_one_rebuild() {
    let source = Arc::new(GatedSource::new(
        false,
        vec![listed_entry(
            "new-1",
            "doc.txt",
            Some("2026-11-28T00:00:00Z"),
        )],
    ));
    let h = Harness::with_source(source.clone());
    let sid = h.login("acc-pre0008").await;
    seed_active(
        &h,
        "acc-pre0008",
        &[indexed_entry("old-1", "doc.txt", None)],
        SearchCoverage {
            source: CoverageSource::Local,
            completeness: CoverageCompleteness::Complete,
            reason: None,
        },
    );
    h.store
        .predates_0008
        .lock()
        .unwrap()
        .insert("acc-pre0008".into(), true);

    h.service.clone().on_sign_in(&sid);
    h.service.clone().on_sign_in(&sid);
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    assert_eq!(source.calls.load(Relaxed), 1);

    // Post-0008 generation with null created_at does not loop.
    h.store
        .predates_0008
        .lock()
        .unwrap()
        .insert("acc-pre0008".into(), false);
    h.session
        .logout(LogoutInput {
            expected_session_id: Some(sid),
            ..Default::default()
        })
        .await
        .unwrap();
    let sid2 = h.login("acc-pre0008").await;
    h.service.clone().on_sign_in(&sid2);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(source.calls.load(Relaxed), 1);
}

#[tokio::test]
async fn auto_build_suppression_prevents_upgrade_rebuild_on_sign_in() {
    let source = Arc::new(GatedSource::new(
        false,
        vec![listed_entry(
            "new-1",
            "doc.txt",
            Some("2026-11-28T00:00:00Z"),
        )],
    ));
    let h = Harness::with_source(source.clone());
    let sid = h.login("acc-suppressed").await;
    h.service.set_entry_limit_for_test(100);

    // clear_account suppresses automatic builds for the account.
    h.service.clear_account(&sid).unwrap();
    seed_active(
        &h,
        "acc-suppressed",
        &[indexed_entry("old-1", "doc.txt", Some(100))],
        SearchCoverage {
            source: CoverageSource::Local,
            completeness: CoverageCompleteness::Partial,
            reason: Some(CoverageReason::Limit),
        },
    );

    h.service.clone().on_sign_in(&sid);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(source.calls.load(Relaxed), 0);
}

#[tokio::test]
async fn legacy_small_timestamps_trigger_one_rebuild_and_epoch_gen_skips_next_sign_in() {
    const EPOCH_NOW_MS: i64 = 1_795_800_000_000;
    let source = Arc::new(GatedSource::new(
        false,
        vec![listed_entry("new-1", "doc.txt", None)],
    ));
    let h = Harness::with_source(source.clone());
    h.clock.advance(EPOCH_NOW_MS - h.clock.now_ms.load(Relaxed));
    let sid = h.login("acc-d3-legacy").await;

    // Seed an active generation with legacy small monotonic timestamps (< 10^12)
    // and missing created_at.
    seed_active(
        &h,
        "acc-d3-legacy",
        &[indexed_entry("old-1", "doc.txt", None)],
        SearchCoverage {
            source: CoverageSource::Local,
            completeness: CoverageCompleteness::Complete,
            reason: None,
        },
    );
    h.store
        .predates_0008
        .lock()
        .unwrap()
        .insert("acc-d3-legacy".into(), true);

    // First sign-in triggers exactly one D2 rebuild, producing an epoch-stamped generation.
    h.service.clone().on_sign_in(&sid);
    h.service.clone().on_sign_in(&sid);
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    assert_eq!(source.calls.load(Relaxed), 1);

    let active = h.store.status("acc-d3-legacy").unwrap().active.unwrap();
    assert!(
        mypikpak_core::search::is_known_epoch_ms(active.last_full_build_at_ms.unwrap()),
        "expected rebuilt generation to carry epoch timestamp, got {:?}",
        active.last_full_build_at_ms
    );

    // Even if the rebuilt generation still has rows lacking created_at, its
    // epoch timestamp is post-0008 so the next sign-in does NOT rebuild again.
    h.store
        .predates_0008
        .lock()
        .unwrap()
        .insert("acc-d3-legacy".into(), false);
    h.session
        .logout(LogoutInput {
            expected_session_id: Some(sid),
            ..Default::default()
        })
        .await
        .unwrap();
    let sid2 = h.login("acc-d3-legacy").await;
    h.service.clone().on_sign_in(&sid2);
    let _ = h.service.status(&sid2).unwrap();
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(source.calls.load(Relaxed), 1);

    // Unknown (< 10^12) last_reconciled_at_ms on folder coverage is stale; epoch is fresh.
    assert!(
        mypikpak_core::search::FolderCoverage {
            complete: true,
            last_reconciled_at_ms: Some(456),
        }
        .is_stale()
    );
    assert!(
        !mypikpak_core::search::FolderCoverage {
            complete: true,
            last_reconciled_at_ms: Some(EPOCH_NOW_MS),
        }
        .is_stale()
    );
}

#[tokio::test]
async fn should_full_rebuild_treats_legacy_small_timestamp_as_unknown() {
    const EPOCH_NOW_MS: i64 = 1_795_800_000_000;
    let source = Arc::new(GatedSource::new(
        false,
        vec![listed_entry(
            "new-1",
            "doc.txt",
            Some("2026-11-28T00:00:00Z"),
        )],
    ));
    let h = Harness::with_source(source.clone());
    h.clock.advance(EPOCH_NOW_MS - h.clock.now_ms.load(Relaxed));
    let sid = h.login("acc-d3-stale").await;
    seed_active(
        &h,
        "acc-d3-stale",
        &[indexed_entry("old-1", "doc.txt", Some(100))],
        SearchCoverage {
            source: CoverageSource::Local,
            completeness: CoverageCompleteness::Complete,
            reason: None,
        },
    );

    // status() sees legacy last_full_build_at_ms = 20 (< 10^12) vs epoch clock and triggers rebuild.
    let _ = h.service.status(&sid).unwrap();
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    assert_eq!(source.calls.load(Relaxed), 1);
}

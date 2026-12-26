#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use mypikpak_core::drive::DriveRemote;
use mypikpak_core::search::{
    AllPage, FULL_REBUILD_AFTER_MS, L3_MAX_RETRIES, ListedEntry, ObservedDriveRemote,
    SearchIndexStore,
};
use mypikpak_core::session::LogoutInput;
use mypikpak_domain::drive::{EntryId, EntryKind};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::search::SearchIndexPhase;
use mypikpak_domain::time::format_rfc3339_utc_ms;
use search_common::incremental::{Harness, ProgrammableSource, StubDriveRemote, make_entry};
use std::sync::{Arc, Mutex, atomic::Ordering::Relaxed};
use std::time::Duration;

async fn wait_l3_idle(h: &Harness, account: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if !h.service.l3_busy_for_test(account) {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "bounded L3 idle wait timed out"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

#[tokio::test]
async fn forced_incremental_sync_looks_back_ten_minutes_without_advancing_watermark() {
    let source = Arc::new(ProgrammableSource::default());
    let h = Harness::new(source.clone());
    let account = "acc-force-lookback".to_owned();
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    source.changes_sync_times.lock().unwrap().clear();
    let watermark = h.store.status(&account).unwrap().active.unwrap().sync_time;
    let expected = format_rfc3339_utc_ms(h.clock.now_ms.load(Relaxed) - 10 * 60 * 1_000);

    h.service.force_l3_for_account(&account);
    // A status-triggered background L3 may also be in flight; the forced run
    // is the only one that asks from the ten-minute lookback watermark, so
    // wait for that call rather than for it to happen to be the last one.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !source
        .changes_sync_times
        .lock()
        .unwrap()
        .iter()
        .any(|sync_time| sync_time == &expected)
    {
        assert!(
            tokio::time::Instant::now() < deadline,
            "forced incremental sync never ran"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(
        h.store.status(&account).unwrap().active.unwrap().sync_time,
        watermark
    );
}

/// LC-7: a forced sync that fails is reported with its operation and code. The
/// line carries no account, name or id.
#[tokio::test]
async fn failed_forced_incremental_sync_is_reported_with_op_and_code() {
    let source = Arc::new(ProgrammableSource::default());
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = lines.clone();
    let h = Harness::with_source_and_diag(
        source.clone(),
        Arc::new(move |line| sink.lock().unwrap().push(line)),
    );
    let account = "acc-force-failure".to_owned();
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    wait_l3_idle(&h, &account).await;
    let failures = || -> Vec<String> {
        lines
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.starts_with("op="))
            .cloned()
            .collect()
    };

    // A run that works reports no failure.
    let calls = source.changes_calls.load(Relaxed);
    h.service.force_l3_for_account(&account);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while source.changes_calls.load(Relaxed) == calls {
        assert!(tokio::time::Instant::now() < deadline, "sync never ran");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(failures(), Vec::<String>::new());

    // 404 `file_invalid_file_filters` arrives here as `DriveNotFound`.
    source
        .changes_queue
        .lock()
        .unwrap()
        .extend((0..16).map(|_| Err(DomainError::DriveNotFound)));
    h.service.force_l3_for_account(&account);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while failures().is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the failure was dropped silently"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(failures(), ["op=search.l3.force code=drive_not_found"]);
}

#[tokio::test]
async fn lc78_a_force_sync_session_answers_with_source_result_and_keeps_failure_log() {
    let source = Arc::new(ProgrammableSource::default());
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = lines.clone();
    let h = Harness::with_source_and_diag(
        source.clone(),
        Arc::new(move |line| sink.lock().unwrap().push(line)),
    );
    let account = "acc-lc78-force".to_owned();
    let sid = h.login(&account).await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    wait_l3_idle(&h, &account).await;
    lines.lock().unwrap().clear();

    assert_eq!(h.service.force_l3_for_session(&sid).await, Ok(()));
    assert!(
        !lines
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.starts_with("op=search.l3.force"))
    );

    source
        .changes_queue
        .lock()
        .unwrap()
        .push_back(Err(DomainError::NetworkFailed));
    assert_eq!(
        h.service.force_l3_for_session(&sid).await,
        Err(DomainError::NetworkFailed)
    );
    assert!(
        lines
            .lock()
            .unwrap()
            .iter()
            .any(|line| line == "op=search.l3.force code=network_failed")
    );
}

#[tokio::test]
async fn list_all_vs_crawl_request_counts_and_duplicate_token() {
    let source = Arc::new(ProgrammableSource::default());
    {
        let mut entries = source.entries.lock().unwrap();
        for f in 0..10 {
            entries.push(ListedEntry {
                entry: make_entry(
                    &format!("dir-{f}"),
                    &format!("Dir {f}"),
                    EntryKind::Folder,
                    None,
                ),
                parent_id: None,
                created_at: None,
                shared: false,
                uploaded: false,
                trashed: false,
            });
        }
        for i in 0..1_190 {
            let parent = EntryId(format!("dir-{}", i % 10));
            entries.push(ListedEntry {
                entry: make_entry(
                    &format!("f-{i}"),
                    &format!("file-{i}.txt"),
                    EntryKind::File,
                    None,
                ),
                parent_id: Some(parent),
                created_at: None,
                shared: false,
                uploaded: false,
                trashed: false,
            });
        }
    }
    *source.sync_time.lock().unwrap() = "2026-03-01T00:00:00Z".into();

    let h = Harness::new(source.clone());
    let sid = h.login("acc-list-all").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    // 1200 items / 500 per page = 3 requests; 0 crawl calls.
    assert_eq!(source.list_all_calls.load(Relaxed), 3);
    assert_eq!(source.crawl_calls.load(Relaxed), 0);
    // Every page carries the same parseable sync_time, so the D9c max = that value.
    assert_eq!(
        h.store.active("acc-list-all").unwrap().sync_time.as_deref(),
        Some("2026-03-01T00:00:00Z")
    );

    // Fallback to crawl when list_all is unsupported.
    let crawl_source = Arc::new(ProgrammableSource {
        list_all_enabled: false,
        ..Default::default()
    });
    crawl_source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("d1", "Folder1", EntryKind::Folder, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h2 = Harness::new(crawl_source.clone());
    let sid2 = h2.login("acc-crawl").await;
    assert_eq!(h2.wait_until_settled(&sid2).await, SearchIndexPhase::Active);
    assert_eq!(crawl_source.list_all_calls.load(Relaxed), 0);
    assert_eq!(crawl_source.crawl_calls.load(Relaxed), 2);
    assert!(
        h2.store
            .folder_coverage("acc-crawl", Some("d1"))
            .unwrap()
            .complete,
        "crawl builds must mark every fully enumerated folder covered"
    );

    // Duplicate page token in list_all fails the build.
    let dup_source = Arc::new(ProgrammableSource {
        duplicate_list_all_token: true,
        ..Default::default()
    });
    {
        let mut entries = dup_source.entries.lock().unwrap();
        for i in 0..600 {
            entries.push(ListedEntry {
                entry: make_entry(
                    &format!("d-{i}"),
                    &format!("item-{i}"),
                    EntryKind::File,
                    None,
                ),
                parent_id: None,
                created_at: None,
                shared: false,
                uploaded: false,
                trashed: false,
            });
        }
    }
    let h3 = Harness::new(dup_source);
    let sid3 = h3.login("acc-dup").await;
    assert_eq!(h3.wait_until_settled(&sid3).await, SearchIndexPhase::Failed);
}

#[tokio::test]
async fn l3_throttle_retry_budget_and_stop_on_unauthenticated() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("e1", "alpha.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source.clone());
    let sid = h.login("acc-l3").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    wait_l3_idle(&h, "acc-l3").await;
    let baseline = source.changes_calls.load(Relaxed);

    // Trigger multiple times within 1s -> 1 immediate + at most 1 coalesced trailing call.
    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    wait_l3_idle(&h, "acc-l3").await;
    assert_eq!(source.changes_calls.load(Relaxed), baseline + 2);

    // Retry budget: 11 consecutive errors => 1 initial + 10 retries = 11 calls, then stops.
    h.clock.advance(2_000);
    {
        let mut q = source.changes_queue.lock().unwrap();
        for _ in 0..=L3_MAX_RETRIES + 2 {
            q.push_back(Err(DomainError::NetworkFailed));
        }
    }
    let before_retry = source.changes_calls.load(Relaxed);
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    wait_l3_idle(&h, "acc-l3").await;
    assert_eq!(
        source.changes_calls.load(Relaxed) - before_retry,
        usize::from(L3_MAX_RETRIES) + 1
    );

    // Stop on unauthenticated (AuthExpired): stops after 1 call, no retries.
    source.changes_queue.lock().unwrap().clear();
    source
        .changes_queue
        .lock()
        .unwrap()
        .push_back(Err(DomainError::AuthExpired));
    h.clock.advance(2_000);
    let before_unauth = source.changes_calls.load(Relaxed);
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    wait_l3_idle(&h, "acc-l3").await;
    assert_eq!(source.changes_calls.load(Relaxed) - before_unauth, 1);

    // Also stops on logout (session becomes unauthenticated).
    h.session
        .logout(LogoutInput {
            expected_session_id: Some(sid),
            ..Default::default()
        })
        .await
        .unwrap();
    h.clock.advance(2_000);
    let before_logout = source.changes_calls.load(Relaxed);
    h.service.trigger_l3_for_account(&"acc-l3".to_owned());
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(source.changes_calls.load(Relaxed), before_logout);
}

#[tokio::test]
async fn l3_watermark_advance_trashed_deletion_and_non_advance_on_failure() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("keep-1", "keep-file.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("del-1", "trash-me.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    *source.sync_time.lock().unwrap() = "2026-01-01T00:00:00Z".into();

    let h = Harness::new(source.clone());
    let sid = h.login("acc-wm").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);

    // Queue a change batch: del-1 is trashed, add-1 is added, sync_time advances
    // to a later, parseable instant (D9c keeps the greatest page sync_time).
    source.changes_queue.lock().unwrap().push_back(Ok(AllPage {
        items: vec![
            ListedEntry {
                entry: make_entry("del-1", "trash-me.txt", EntryKind::File, None),
                parent_id: None,
                created_at: None,
                shared: false,
                uploaded: false,
                trashed: true,
            },
            ListedEntry {
                entry: make_entry("add-1", "fresh-added.txt", EntryKind::File, None),
                parent_id: None,
                created_at: None,
                shared: false,
                uploaded: false,
                trashed: false,
            },
        ],
        next_token: None,
        sync_time: Some("2026-01-02T00:00:00Z".into()),
        skipped_entries: 0,
    }));
    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&"acc-wm".to_owned());
    wait_l3_idle(&h, "acc-wm").await;
    assert_eq!(
        h.store.active("acc-wm").unwrap().sync_time.as_deref(),
        Some("2026-01-02T00:00:00Z")
    );
    let g = h.store.active("acc-wm").unwrap().generation;
    assert!(
        h.store
            .query_page("acc-wm", g, "trash-me", None, None, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        h.store
            .query_page("acc-wm", g, "fresh-added", None, None, 10)
            .unwrap()
            .len(),
        1
    );

    // Store failure on patch commit: watermark must NOT advance to the later
    // instant; it stays at the last successfully applied page's max.
    h.store.fail_next_patch.store(true, Relaxed);
    source.changes_queue.lock().unwrap().push_back(Ok(AllPage {
        items: Vec::new(),
        next_token: None,
        sync_time: Some("2026-01-03T00:00:00Z".into()),
        skipped_entries: 0,
    }));
    h.clock.advance(2_000);
    h.service.trigger_l3_for_account(&"acc-wm".to_owned());
    wait_l3_idle(&h, "acc-wm").await;
    assert_eq!(
        h.store.active("acc-wm").unwrap().sync_time.as_deref(),
        Some("2026-01-02T00:00:00Z")
    );
}

#[tokio::test]
async fn double_write_during_build_and_l4_repair_and_3day_rebuild() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        ListedEntry {
            entry: make_entry("base-1", "base-item.txt", EntryKind::File, None),
            parent_id: None,
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
        ListedEntry {
            entry: make_entry("orphan-1", "orphan-item.txt", EntryKind::File, None),
            parent_id: Some(EntryId("missing-parent".into())),
            created_at: None,
            shared: false,
            uploaded: false,
            trashed: false,
        },
    ]);
    let (entered, release) = source.arm_gate();
    let h = Harness::new(source.clone());
    let sid = h.login("acc-dw").await;
    let account = "acc-dw".to_owned();

    let _ = h.service.status(&sid).unwrap();
    tokio::time::timeout(Duration::from_secs(2), entered)
        .await
        .unwrap()
        .unwrap();

    // Write-through while build is paused.
    let inner_drive = Arc::new(StubDriveRemote::default());
    let observed_drive = ObservedDriveRemote::new(inner_drive.clone(), h.service.clone());
    observed_drive
        .create_folder(&account, None, "DuringBuildFolder")
        .await
        .unwrap();

    let _ = release.send(());
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let g = h.store.active("acc-dw").unwrap().generation;
    assert_eq!(
        h.store
            .query_page("acc-dw", g, "duringbuildfolder", None, None, 10)
            .unwrap()
            .len(),
        1
    );

    // F15: known local ancestor chain resolves detail locally; missing ancestor
    // falls back to network, and L4 removes DriveNotFound hits from active gen.
    assert!(
        observed_drive
            .get_entry(&account, &EntryId("base-1".into()))
            .await
            .is_ok()
    );
    *inner_drive.get_result.lock().unwrap() = Some(Err(DomainError::DriveNotFound));
    assert_eq!(
        observed_drive
            .get_entry(&account, &EntryId("orphan-1".into()))
            .await,
        Err(DomainError::DriveNotFound)
    );
    assert!(
        h.store
            .query_page("acc-dw", g, "orphan-item", None, None, 10)
            .unwrap()
            .is_empty()
    );

    // L4: advancing clock > 3 days triggers background rebuild on status().
    h.clock.advance(FULL_REBUILD_AFTER_MS + 1);
    let _ = h.service.status(&sid).unwrap();
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    assert!(h.store.active("acc-dw").unwrap().generation > g);
}

#[tokio::test]
async fn retry_policy_l3_sync() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().push(ListedEntry {
        entry: make_entry("e1", "alpha.txt", EntryKind::File, None),
        parent_id: None,
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    });
    let h = Harness::new(source.clone());
    let sid = h.login("acc-l3-policy").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    for _ in 0..30 {
        tokio::task::yield_now().await;
    }
    h.clock.advance(2_000);

    // Retryable failures: 1 initial attempt + L3_MAX_RETRIES, each waiting 2 s.
    source.changes_queue.lock().unwrap().clear();
    {
        let mut queue = source.changes_queue.lock().unwrap();
        for _ in 0..=L3_MAX_RETRIES + 1 {
            queue.push_back(Err(DomainError::NetworkFailed));
        }
    }
    let baseline = source.changes_calls.load(Relaxed);
    h.clock.sleeps.lock().unwrap().clear();
    h.service
        .trigger_l3_for_account(&"acc-l3-policy".to_owned());
    wait_l3_idle(&h, "acc-l3-policy").await;
    assert_eq!(
        source.changes_calls.load(Relaxed) - baseline,
        usize::from(L3_MAX_RETRIES) + 1
    );
    assert_eq!(
        *h.clock.sleeps.lock().unwrap(),
        vec![2_000; usize::from(L3_MAX_RETRIES)],
        "constant 2 s legacy retry delay"
    );

    // Non-retryable failures stop after a single attempt with no sleep.
    source.changes_queue.lock().unwrap().clear();
    source
        .changes_queue
        .lock()
        .unwrap()
        .push_back(Err(DomainError::AuthExpired));
    h.clock.advance(2_000);
    let baseline = source.changes_calls.load(Relaxed);
    h.clock.sleeps.lock().unwrap().clear();
    h.service
        .trigger_l3_for_account(&"acc-l3-policy".to_owned());
    wait_l3_idle(&h, "acc-l3-policy").await;
    assert_eq!(source.changes_calls.load(Relaxed) - baseline, 1);
    assert!(h.clock.sleeps.lock().unwrap().is_empty());
}

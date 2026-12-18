#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use mypikpak_core::{
    drive::DriveRemote,
    search::{IndexPatch, SearchIndexStore},
};
use mypikpak_domain::{
    drive::{DrivePage, EntryId, FilterCategory},
    search::SearchIndexPhase,
};
use search_common::{
    audit_a_remote::{Recorded, doc, drive_query, folder, listed, remote},
    incremental::{Harness, ProgrammableSource},
};
use std::sync::{Arc, atomic::Ordering::Relaxed};

#[tokio::test]
async fn perf_r8_folder_stats_cache_hits_same_generation_and_invalidates_on_patch() {
    let source = Arc::new(ProgrammableSource::default());
    let mut directory = listed(folder("dir", "Dir"), None);
    directory.created_at = Some("2026-11-28T03:04:05Z".into());
    source
        .entries
        .lock()
        .unwrap()
        .extend([directory, listed(doc("one", "One"), Some("dir"))]);
    let h = Harness::new(source);
    let sid = h.login("stats").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let remote = remote(&Arc::new(Recorded::default()), &h.service);
    let account = "stats".to_owned();
    let id = EntryId("dir".into());
    let first = remote
        .get_entry(&account, &id)
        .await
        .unwrap()
        .folder_stats
        .unwrap();
    assert_eq!(first.file_count, 1);
    h.store
        .apply_active_patches(&account, &[IndexPatch::Delete("one".into())], None)
        .unwrap();
    let cached = remote
        .get_entry(&account, &id)
        .await
        .unwrap()
        .folder_stats
        .unwrap();
    assert_eq!(cached, first);
    h.service
        .apply_changes(&account, vec![IndexPatch::Delete("one".into())]);
    let refreshed = remote
        .get_entry(&account, &id)
        .await
        .unwrap()
        .folder_stats
        .unwrap();
    assert_eq!(refreshed.file_count, 0);
}

#[tokio::test]
async fn perf_r8_folder_reconcile_skips_within_30s_cooldown_and_resets_after_write() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed(folder("dir", "Dir"), None),
        listed(doc("one", "One"), Some("dir")),
    ]);
    let h = Harness::new(source);
    let sid = h.login("cooldown").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let recorded = Arc::new(Recorded::default());
    recorded.queue_reconcile(DrivePage {
        items: vec![doc("one", "One")],
        next_cursor: None,
    });
    recorded.queue_reconcile(DrivePage {
        items: vec![doc("two", "Two")],
        next_cursor: None,
    });
    let remote = remote(&recorded, &h.service);
    let account = "cooldown".to_owned();
    for expected in [1, 1] {
        let first = remote
            .list_directory(&account, &drive_query("dir", FilterCategory::All, None))
            .await
            .unwrap();
        let cursor = first.next_cursor.unwrap();
        remote
            .list_directory(
                &account,
                &drive_query("dir", FilterCategory::All, Some(cursor)),
            )
            .await
            .unwrap();
        assert_eq!(recorded.reconcile_calls.load(Relaxed), expected);
    }
    h.service
        .apply_changes(&account, vec![IndexPatch::Delete("one".into())]);
    let first = remote
        .list_directory(&account, &drive_query("dir", FilterCategory::All, None))
        .await
        .unwrap();
    remote
        .list_directory(
            &account,
            &drive_query("dir", FilterCategory::All, first.next_cursor),
        )
        .await
        .unwrap();
    assert_eq!(recorded.reconcile_calls.load(Relaxed), 2);
}

#[tokio::test]
async fn perf_r8_concurrent_patch_prevents_reconcile_from_recording_cooldown() {
    let source = Arc::new(ProgrammableSource::default());
    source.entries.lock().unwrap().extend([
        listed(folder("dir", "Dir"), None),
        listed(doc("one", "One"), Some("dir")),
    ]);
    let h = Harness::new(source);
    let sid = h.login("race").await;
    assert_eq!(h.wait_until_settled(&sid).await, SearchIndexPhase::Active);
    let recorded = Arc::new(Recorded::default());
    recorded.queue_reconcile(DrivePage {
        items: vec![doc("one", "One")],
        next_cursor: None,
    });
    recorded.queue_reconcile(DrivePage {
        items: vec![doc("one", "One")],
        next_cursor: None,
    });
    let (release, wait) = tokio::sync::oneshot::channel();
    *recorded.inner.list_gate.lock().unwrap() = Some(wait);
    let remote = remote(&recorded, &h.service);
    let account = "race".to_owned();
    let first = remote
        .list_directory(&account, &drive_query("dir", FilterCategory::All, None))
        .await
        .unwrap();
    let running = {
        let remote = remote.clone();
        let account = account.clone();
        tokio::spawn(async move {
            remote
                .list_directory(
                    &account,
                    &drive_query("dir", FilterCategory::All, first.next_cursor),
                )
                .await
        })
    };
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while recorded.reconcile_calls.load(Relaxed) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    h.service
        .apply_changes(&account, vec![IndexPatch::Delete("one".into())]);
    release.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), running)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let next = remote
        .list_directory(&account, &drive_query("dir", FilterCategory::All, None))
        .await
        .unwrap();
    remote
        .list_directory(
            &account,
            &drive_query("dir", FilterCategory::All, next.next_cursor),
        )
        .await
        .unwrap();
    assert_eq!(recorded.reconcile_calls.load(Relaxed), 2);
}

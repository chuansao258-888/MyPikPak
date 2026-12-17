#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod playback_common;
mod playback_switch_common;

use std::sync::{Arc, atomic::Ordering};

use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, MediaCategory},
};
use playback_common::{Latch, entry, with_timeout};
use playback_switch_common::*;

#[tokio::test(start_paused = true)]
async fn switch_to_prefetched_neighbor_makes_zero_remote_calls() {
    let rig = Rig::new().await;
    let opened = rig.ready("01").await;
    rig.prefetch("02").await;
    let calls = rig.remote.calls.lock().unwrap().clone();
    let switched = rig.select(&opened.key, "02").await.unwrap();
    assert_eq!(switched.key.generation, opened.key.generation + 1);
    assert_eq!(*rig.remote.calls.lock().unwrap(), calls);
    assert_eq!(rig.marks()[0], "cache");
    assert!(rig.grants()[1].starts_with("grant-02-"));
}

#[tokio::test(start_paused = true)]
async fn grantless_prefetch_hit_still_refreshes_once() {
    let rig = Rig::new().await;
    rig.remote.script("02", Reply::Grantless);
    let opened = rig.ready("01").await;
    rig.prefetch("02").await;
    rig.select(&opened.key, "02").await.unwrap();
    assert_eq!(rig.remote.for_entry("02"), [Call::Open, Call::Refresh]);
    assert_eq!(rig.grants()[1], "refresh-02");
    assert_eq!(rig.marks()[0], "cache");
}

#[tokio::test(start_paused = true)]
async fn cold_singleton_queue_prefetches_after_film_update() {
    let rig = Rig::new().await;
    let siblings = rig.gate_siblings();
    let opened = rig.open(WINDOW, "01").await;
    assert_eq!(opened.film.items.len(), 1);
    entered(&siblings).await;
    assert_eq!(rig.remote.for_entry("02"), []);
    let foreground = rig.foreground.enter();
    siblings.finish();
    rig.siblings(WINDOW).await;
    assert!(rig.current().film.items.len() > 1);
    flush_ready_tasks().await;
    assert_eq!(rig.remote.for_entry("02"), []);
    drop(foreground);
    rig.prefetch("02").await;
    assert_eq!(rig.remote.for_entry("02"), [Call::Open]);
}

#[tokio::test(start_paused = true)]
async fn switch_aborts_running_driver_before_resolve_no_late_insert() {
    let rig = Rig::new().await;
    let old_driver = rig.remote.park("02", Reply::Ready);
    let switch_resolve = rig.remote.park("02", Reply::Ready);
    let opened = rig.ready("01").await;
    entered(&old_driver).await;
    let task = rig.spawn_select(&opened.key, "02");
    entered(&switch_resolve).await;
    assert_eq!(rig.remote.cancelled.load(Ordering::SeqCst), 1);
    old_driver.finish();
    switch_resolve.finish();
    join(task).await.unwrap();
    assert_eq!(rig.remote.for_entry("02"), [Call::Open, Call::Open]);
    assert_eq!(rig.marks()[0], "network");
    assert_eq!(rig.grants()[1], "grant-02-3");
    // Reopen's network resolve did not use a late grant from the aborted driver.
    rig.open(SECONDARY, "02").await;
    assert_eq!(rig.remote.for_entry("02"), [Call::Open; 3]);
}

#[tokio::test(start_paused = true)]
async fn cached_grant_replaced_retries_once_then_succeeds() {
    let rig = Rig::new().await;
    let opened = rig.ready("01").await;
    rig.prefetch("02").await;
    rig.fail_start(DomainError::TransferSourceExpired);
    let switched = rig.select(&opened.key, "02").await.unwrap();
    assert_eq!(switched.key.generation, opened.key.generation + 1);
    assert_eq!(rig.remote.for_entry("02"), [Call::Open, Call::Open]);
    let grants = rig.grants();
    assert_eq!(&grants[1..], ["grant-02-2", "grant-02-3"]);
    assert_eq!(
        &rig.marks()[..4],
        ["cache", "network", "started", "committed"]
    );
}

#[tokio::test(start_paused = true)]
async fn cached_grant_expiring_retry_after_deadline_returns_timeout_current_kept() {
    let rig = Rig::new().await;
    let opened = rig.ready("01").await;
    rig.prefetch("02").await;
    let start = Latch::new();
    rig.controller.gate_next_start(start.clone());
    rig.fail_start(DomainError::SourceUnreadable);
    let task = rig.spawn_select(&opened.key, "02");
    entered(&start).await;
    tokio::time::advance(DEADLINE).await;
    assert!(!task.is_finished(), "native start owns its own bound");
    let foreground = rig.foreground.enter();
    start.finish();
    assert_eq!(join(task).await, Err(DomainError::PlaybackOpenTimeout));
    assert_eq!(rig.current().key, opened.key);
    assert_eq!(rig.starts(), 2);
    assert_eq!(rig.remote.for_entry("02"), [Call::Open]);
    assert!(rig.released().is_empty());
    drop(foreground);
}

#[tokio::test(start_paused = true)]
async fn stale_session_is_terminal_no_retry() {
    for error in [DomainError::StaleSession, DomainError::SessionChanged] {
        let rig = Rig::new().await;
        let opened = rig.ready("01").await;
        rig.prefetch("02").await;
        let _foreground = rig.foreground.enter();
        rig.fail_start(error);
        assert_eq!(rig.select(&opened.key, "02").await, Err(error));
        assert_eq!(rig.starts(), 2);
        assert_eq!(rig.remote.for_entry("02"), [Call::Open]);
        assert_eq!(rig.current().key, opened.key);
    }
}

async fn time_out_network(rig: &Rig) -> mypikpak_domain::playback::SessionKey {
    let opened = rig.ready("01").await;
    let resolve = rig.remote.park("04", Reply::Ready);
    let task = rig.spawn_select(&opened.key, "04");
    entered(&resolve).await;
    tokio::time::advance(DEADLINE - std::time::Duration::from_secs(1)).await;
    assert!(!task.is_finished());
    tokio::time::advance(std::time::Duration::from_secs(1)).await;
    assert_eq!(join(task).await, Err(DomainError::PlaybackOpenTimeout));
    assert_eq!(rig.current().key, opened.key);
    assert_eq!(rig.starts(), 1);
    opened.key
}

#[tokio::test(start_paused = true)]
async fn reopen_network_hang_times_out_at_15s() {
    time_out_network(&Rig::new().await).await;
}

#[tokio::test(start_paused = true)]
async fn subsequent_switch_succeeds() {
    let rig = Rig::new().await;
    let key = time_out_network(&rig).await;
    rig.remote.script("04", Reply::Fallback);
    let switched = rig.select(&key, "04").await.unwrap();
    assert_eq!(switched.key.generation, key.generation + 1);
    assert_eq!(
        rig.remote.for_entry("04"),
        [Call::Open, Call::Open, Call::Resolve, Call::Refresh]
    );
}

#[tokio::test(start_paused = true)]
async fn close_during_publication_no_cache_insert() {
    let rig = Rig::new().await;
    rig.remote
        .script("02", Reply::Close(Arc::downgrade(&rig.service)));
    rig.open(WINDOW, "01").await;
    until("close at resolve completion", || {
        !rig.service.has_window(WINDOW)
    })
    .await;
    assert_eq!(rig.remote.for_entry("02"), [Call::Open]);
    rig.open(SECONDARY, "02").await;
    assert_eq!(rig.remote.for_entry("02"), [Call::Open, Call::Open]);
}

#[tokio::test(start_paused = true)]
async fn film_update_inflight_at_close_does_not_restart_driver() {
    let rig = Rig::new().await;
    let siblings = rig.gate_siblings();
    rig.open(WINDOW, "01").await;
    entered(&siblings).await;
    rig.close().await;
    siblings.finish();
    flush_ready_tasks().await;
    assert_eq!(
        *rig.remote.calls.lock().unwrap(),
        [(Call::Open, "01".into())]
    );
}

#[tokio::test(start_paused = true)]
async fn prefetch_result_dropped_after_account_switch() {
    let mut rig = Rig::new().await;
    let gate = rig.remote.park("02", Reply::Ready);
    rig.ready("03").await;
    entered(&gate).await;
    rig.auth.switch_account("account-b").await;
    gate.finish();
    flush_ready_tasks().await;
    // After rejecting this completion, the stale driver stops before its
    // other neighbour. The new login must also fetch its own grant.
    assert_eq!(rig.remote.for_entry("04"), []);
    rig.open(SECONDARY, "02").await;
    assert_eq!(rig.remote.for_entry("02"), [Call::Open, Call::Open]);
    assert_ne!(rig.grants().last().unwrap(), "grant-02-2");
}

#[tokio::test(start_paused = true)]
async fn prefetch_only_video_neighbors_pm1_no_media_reads() {
    let mut image = entry("image", MediaCategory::Image, Some("root"));
    image.modified_at = Some("2026-01-02".into());
    let mut current = video("03");
    current.modified_at = Some("2026-01-01".into());
    let rig = Rig::with_film(
        None,
        vec![video("01"), video("02"), current, video("04"), image],
    )
    .await;
    let opened = rig.ready("03").await;
    assert_eq!(opened.film.items[0].entry_id.0, "image");
    assert_eq!(opened.film.index, 1);
    rig.prefetch("01").await;
    flush_ready_tasks().await;
    assert_eq!(
        *rig.remote.calls.lock().unwrap(),
        [(Call::Open, "03".into()), (Call::Open, "01".into())]
    );

    let rig = Rig::new().await;
    rig.ready("03").await;
    rig.prefetch("04").await;
    assert_eq!(
        *rig.remote.calls.lock().unwrap(),
        [
            (Call::Open, "03".into()),
            (Call::Open, "02".into()),
            (Call::Open, "04".into()),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn failed_switch_evicts_target_for_epoch_only() {
    let mut rig = Rig::new().await;
    let old = rig.ready("01").await;
    rig.prefetch("02").await;
    let gate = Latch::new();
    rig.controller.gate_next_start(gate.clone());
    rig.fail_start(DomainError::NetworkFailed);
    let failed = rig.spawn_select(&old.key, "02");
    entered(&gate).await;
    rig.auth.switch_account("account-a").await;
    rig.open(SECONDARY, "02").await;
    assert_eq!(rig.remote.for_entry("02"), [Call::Open, Call::Open]);
    gate.finish();
    assert_eq!(join(failed).await, Err(DomainError::NetworkFailed));
    rig.open("viewer-probe", "02").await;
    assert_eq!(
        rig.remote.for_entry("02"),
        [Call::Open, Call::Open],
        "new epoch cache survived"
    );

    let rig = Rig::new().await;
    let old = rig.ready("01").await;
    rig.prefetch("02").await;
    let _foreground = rig.foreground.enter();
    rig.fail_start(DomainError::NetworkFailed);
    assert_eq!(
        rig.select(&old.key, "02").await,
        Err(DomainError::NetworkFailed)
    );
    rig.open(SECONDARY, "02").await;
    assert_eq!(
        rig.remote.for_entry("02"),
        [Call::Open, Call::Open],
        "failed epoch was evicted"
    );
}

#[tokio::test(start_paused = true)]
async fn open_cached_grant_replaced_retries_once() {
    let rig = Rig::new().await;
    rig.ready("01").await;
    rig.prefetch("02").await;
    rig.fail_start(DomainError::TransferSourceExpired);
    let opened = rig.open(SECONDARY, "02").await;
    assert_eq!(opened.key.generation, 1);
    assert_eq!(rig.remote.for_entry("02"), [Call::Open, Call::Open]);
    assert_eq!(&rig.grants()[1..], ["grant-02-2", "grant-02-3"]);
}

#[tokio::test(start_paused = true)]
async fn film_update_during_reopen_does_not_restart_driver_until_reopen_settles() {
    let rig = Rig::with_film(
        Some(vec![video("01"), video("02")]),
        vec![video("01"), video("02"), video("03")],
    )
    .await;
    let siblings = rig.gate_siblings();
    let driver = rig.remote.park("02", Reply::Ready);
    let resolve = rig.remote.park("02", Reply::Ready);
    let opened = rig.open(WINDOW, "01").await;
    entered(&siblings).await;
    entered(&driver).await;
    let task = rig.spawn_select(&opened.key, "02");
    entered(&resolve).await;
    siblings.finish();
    rig.siblings(WINDOW).await;
    flush_ready_tasks().await;
    assert_eq!(rig.remote.for_entry("02"), [Call::Open, Call::Open]);
    assert_eq!(rig.remote.for_entry("03"), []);
    resolve.finish();
    let switched = join(task).await.unwrap();
    assert_eq!(switched.film.items.len(), 3);
    rig.prefetch("03").await;
    assert_eq!(rig.remote.for_entry("03"), [Call::Open]);
}

#[tokio::test(start_paused = true)]
async fn reopen_error_clears_switching_and_reinstalls_driver() {
    let rig = Rig::new().await;
    let original = rig.remote.park("02", Reply::Ready);
    let restarted = rig.remote.park("02", Reply::Ready);
    rig.remote
        .script("03", Reply::Fail(DomainError::NetworkFailed));
    let opened = rig.ready("01").await;
    entered(&original).await;
    assert_eq!(
        rig.select(&opened.key, "03").await,
        Err(DomainError::NetworkFailed)
    );
    entered(&restarted).await;
    assert_eq!(rig.current().key, opened.key);
    assert_eq!(rig.remote.cancelled.load(Ordering::SeqCst), 1);
    restarted.finish();
    flush_ready_tasks().await;
    let result = with_timeout(
        "use reinstated prefetch",
        rig.service.control(
            &opened.key,
            &rig.auth.session_id,
            mypikpak_domain::playback::PlaybackAction::Select(EntryId("02".into())),
        ),
    )
    .await
    .unwrap();
    assert_eq!(result.key.generation, opened.key.generation + 1);
    assert_eq!(rig.remote.for_entry("02"), [Call::Open, Call::Open]);
    assert_eq!(rig.marks()[0], "cache");
}

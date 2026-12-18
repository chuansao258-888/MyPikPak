#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod playback_common;
mod playback_switch_common;

use mypikpak_domain::error::DomainError;
use playback_switch_common::*;

#[tokio::test(start_paused = true)]
async fn slow_release_does_not_block_switch_return_released_once() {
    let rig = Rig::new().await;
    let original = rig.ready("01").await;
    let gate = rig.gate_release();
    let switch = rig.spawn_select(&original.key, "02");
    entered(&gate).await;
    let current = join(switch).await.unwrap();
    assert_eq!(current.key.generation, original.key.generation + 1);
    assert_eq!(rig.current().key, current.key);
    assert_eq!(rig.released(), std::slice::from_ref(&original.key));
    assert!(!rig.marks().contains(&"old_released"));
    gate.finish();
    rig.close().await;
    assert_eq!(rig.released(), [original.key, current.key]);
}

#[tokio::test(start_paused = true)]
async fn rapid_switches_with_stalled_release_never_exceed_one_retiring() {
    let rig = Rig::new().await;
    let first = rig.ready("01").await;
    let first_release = rig.gate_release();
    let second = rig.select(&first.key, "02").await.unwrap();
    entered(&first_release).await;

    let second_release = rig.gate_release();
    let third = rig.spawn_select(&second.key, "03");
    until("third resolved", || rig.marks().len() >= 4).await;
    assert_eq!(rig.starts(), 2);
    assert_eq!(rig.released(), std::slice::from_ref(&first.key));
    assert!(!third.is_finished());

    first_release.finish();
    let third = join(third).await.unwrap();
    entered(&second_release).await;
    let fourth = rig.spawn_select(&third.key, "04");
    until("fourth resolved", || rig.marks().len() >= 8).await;
    assert_eq!(rig.starts(), 3);
    assert_eq!(rig.released(), [first.key.clone(), second.key.clone()]);
    assert!(!fourth.is_finished());

    second_release.finish();
    let fourth = join(fourth).await.unwrap();
    rig.close().await;
    assert_eq!(rig.starts(), 4);
    assert_eq!(
        rig.released(),
        [first.key, second.key, third.key, fourth.key]
    );
}

#[tokio::test(start_paused = true)]
async fn capacity_wait_timeout_returns_timeout_nothing_started() {
    let rig = Rig::new().await;
    let first = rig.ready("01").await;
    let retirement = rig.gate_release();
    let current = rig.select(&first.key, "02").await.unwrap();
    entered(&retirement).await;
    let waiting = rig.spawn_select(&current.key, "04");
    until("capacity wait reached", || rig.marks().len() >= 4).await;
    tokio::time::advance(DEADLINE).await;
    assert_eq!(join(waiting).await, Err(DomainError::PlaybackOpenTimeout));
    assert_eq!(rig.current().key, current.key);
    assert_eq!(rig.starts(), 2);
    assert_eq!(rig.released(), std::slice::from_ref(&first.key));

    let waiting_again = rig.spawn_select(&current.key, "05");
    until("same capacity wait reached", || rig.marks().len() >= 5).await;
    assert!(!waiting_again.is_finished());
    assert_eq!(rig.starts(), 2);
    tokio::time::advance(DEADLINE).await;
    assert_eq!(
        join(waiting_again).await,
        Err(DomainError::PlaybackOpenTimeout)
    );

    let close = rig.spawn_close();
    until("close owns the window", || !rig.service.has_window(WINDOW)).await;
    assert!(!close.is_finished());
    assert_eq!(rig.released(), std::slice::from_ref(&first.key));
    retirement.finish();
    join(close).await;
    assert_eq!(rig.released(), [first.key, current.key]);
}

#[tokio::test(start_paused = true)]
async fn close_during_capacity_wait_returns_stale_nothing_started() {
    let rig = Rig::new().await;
    let first = rig.ready("01").await;
    let retirement = rig.gate_release();
    let current = rig.select(&first.key, "02").await.unwrap();
    entered(&retirement).await;
    let waiting = rig.spawn_select(&current.key, "04");
    until("capacity wait reached", || rig.marks().len() >= 4).await;
    let close = rig.spawn_close();
    until("close owns the window", || !rig.service.has_window(WINDOW)).await;
    assert!(!close.is_finished());
    retirement.finish();
    assert_eq!(join(waiting).await, Err(DomainError::StaleSession));
    join(close).await;
    assert_eq!(rig.starts(), 2);
    assert_eq!(rig.released(), [first.key, current.key]);
}

#[tokio::test(start_paused = true)]
async fn immediate_retirement_still_ordered_after_commit() {
    let rig = Rig::new().await;
    let first = rig.ready("01").await;
    rig.prefetch("02").await;
    rig.select(&first.key, "02").await.unwrap();
    until("release mark", || rig.marks().contains(&"old_released")).await;
    assert_eq!(
        rig.marks(),
        ["cache", "started", "committed", "old_released"]
    );
    assert_eq!(rig.released(), [first.key]);
}

#[tokio::test(start_paused = true)]
async fn window_close_awaits_pending_retirement_each_key_once() {
    let rig = Rig::new().await;
    let first = rig.ready("01").await;
    let retirement = rig.gate_release();
    let current = rig.select(&first.key, "02").await.unwrap();
    entered(&retirement).await;
    let close = rig.spawn_close();
    until("close claimed record", || !rig.service.has_window(WINDOW)).await;
    assert!(!close.is_finished());
    assert_eq!(rig.released(), std::slice::from_ref(&first.key));
    retirement.finish();
    join(close).await;
    rig.close().await;
    assert_eq!(rig.released(), [first.key, current.key]);
}

#[tokio::test(start_paused = true)]
async fn replacement_open_shares_the_window_retirement_capacity() {
    use mypikpak_domain::playback::EntryId;
    use playback_common::with_timeout;

    let rig = Rig::new().await;
    let first = rig.ready("01").await;
    let retirement = rig.gate_release();
    let current = rig.select(&first.key, "02").await.unwrap();
    entered(&retirement).await;
    let opening = tokio::spawn({
        let service = rig.service.clone();
        let session = rig.auth.session_id.clone();
        async move { service.open(&session, WINDOW, EntryId("05".into())).await }
    });
    until("replacement resolved", || {
        rig.remote.for_entry("05").contains(&Call::Open)
    })
    .await;
    assert!(!opening.is_finished());
    tokio::time::advance(DEADLINE).await;
    assert_eq!(join(opening).await, Err(DomainError::PlaybackOpenTimeout));
    assert_eq!(rig.current().key, current.key);
    assert_eq!(rig.starts(), 2);

    retirement.finish();
    let opened = with_timeout(
        "replacement after retirement",
        rig.service
            .open(&rig.auth.session_id, WINDOW, EntryId("05".into())),
    )
    .await
    .unwrap();
    assert_eq!(opened.key.generation, current.key.generation + 1);
    rig.close().await;
    assert_eq!(rig.released(), [first.key, current.key, opened.key]);
}

#[tokio::test(start_paused = true)]
async fn retirement_task_panic_does_not_wedge_next_switch() {
    use std::sync::atomic::Ordering;

    let rig = Rig::new().await;
    let first = rig.ready("01").await;
    rig.controller
        .panic_next_release
        .store(true, Ordering::SeqCst);
    let second = rig.select(&first.key, "02").await.unwrap();
    until("panicking release invoked", || !rig.released().is_empty()).await;
    flush_ready_tasks().await;
    let third = rig.select(&second.key, "03").await.unwrap();
    let fourth = rig.select(&third.key, "04").await.unwrap();
    rig.close().await;
    assert_eq!(
        rig.released(),
        [first.key, second.key, third.key, fourth.key]
    );
}

#[tokio::test(start_paused = true)]
async fn open_during_inflight_switch_commits_new_record_before_switch_settles() {
    use mypikpak_domain::playback::EntryId;
    use playback_common::Latch;

    let rig = Rig::new().await;
    let first = rig.ready("01").await;
    let gate = Latch::new();
    rig.controller.gate_next_start(gate.clone());
    let switching = rig.spawn_select(&first.key, "02");
    entered(&gate).await;
    let service = rig.service.clone();
    let session = rig.auth.session_id.clone();
    let opening =
        tokio::spawn(async move { service.open(&session, WINDOW, EntryId("05".into())).await });
    until("replacement committed", || {
        rig.service.window_entry_id(WINDOW).as_deref() == Some("05")
    })
    .await;
    assert!(!switching.is_finished());
    assert!(!opening.is_finished());
    let committed_key = rig.current().key;
    gate.finish();
    assert_eq!(join(switching).await, Err(DomainError::StaleSession));
    let opened = join(opening).await.unwrap();
    assert_eq!(committed_key, opened.key);
    rig.close().await;
    let released = rig.released();
    let starts = rig.controller.m8b.started_with.lock().unwrap();
    assert_eq!(starts.len(), 3);
    for (key, _) in starts.iter() {
        assert_eq!(
            released
                .iter()
                .filter(|released_key| *released_key == key)
                .count(),
            1
        );
    }
}

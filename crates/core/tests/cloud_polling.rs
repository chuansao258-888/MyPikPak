#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "cloud_common/mod.rs"]
mod cloud_common;

use std::{sync::atomic::Ordering::Relaxed, time::Duration};

use cloud_common::{CloudFixture, input, line, next_snapshot, no_snapshot, task};
use mypikpak_core::cloud::state::{POLL_INTERVAL_MS, TAR_STATUS_CONCURRENCY};
use mypikpak_domain::cloud::{CloudTaskKind, CloudTaskState, TarAction, TarPackRequest};
use mypikpak_domain::settings::NotificationKind;

#[tokio::test]
async fn idle_polling_makes_zero_requests_after_initial_refresh() {
    assert_eq!(POLL_INTERVAL_MS, 15_000);
    let fixture = CloudFixture::new().await;
    // Only terminal tasks on server -> zero non-terminal tasks
    fixture.peer.state.lock().unwrap().tasks =
        vec![task("t-done", CloudTaskState::Completed, 1000, 1024)];

    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let initial = next_snapshot(&mut events).await;
    assert!(initial.active.is_empty());
    let initial_lists = fixture.peer.counters().1;
    assert_eq!(initial_lists, 1);

    for _ in 0..5 {
        fixture.clock.advance(POLL_INTERVAL_MS);
        no_snapshot(&mut events).await;
    }
    assert_eq!(
        fixture.peer.counters().1,
        initial_lists,
        "idle polling must make zero requests"
    );
}

#[tokio::test]
async fn active_polling_uses_15s_cadence_and_stops_when_terminal() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Running, 200, 1000)];

    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let initial = next_snapshot(&mut events).await;
    assert_eq!(initial.active.len(), 1);
    let after_sub = fixture.peer.counters().1;

    fixture.clock.advance(POLL_INTERVAL_MS - 1);
    no_snapshot(&mut events).await;
    assert_eq!(fixture.peer.counters().1, after_sub);

    fixture.clock.advance(1);
    let tick1 = next_snapshot(&mut events).await;
    assert_eq!(fixture.peer.counters().1, after_sub + 1);
    assert_eq!(tick1.active.len(), 1);

    // Transition to terminal
    fixture.peer.state.lock().unwrap().tasks =
        vec![task("t1", CloudTaskState::Completed, 1000, 1000)];
    fixture.clock.advance(POLL_INTERVAL_MS);
    let settled = next_snapshot(&mut events).await;
    assert!(settled.active.is_empty());
    let after_settle = fixture.peer.counters().1;

    // Subsequent 15s intervals make zero requests
    for _ in 0..3 {
        fixture.clock.advance(POLL_INTERVAL_MS);
        no_snapshot(&mut events).await;
    }
    assert_eq!(fixture.peer.counters().1, after_settle);
}

#[tokio::test]
async fn wake_on_submit_and_manual_refresh_triggers_immediate_refresh() {
    let fixture = CloudFixture::new().await;
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let _initial = next_snapshot(&mut events).await;
    let baseline = fixture.peer.counters().1;

    // Submit wakes immediately and starts 15s polling while active
    fixture
        .create(input(
            "req-wake",
            vec![line(
                0,
                CloudTaskKind::Url,
                Some("https://example.com/file.bin"),
                None,
                "op-wake",
            )],
        ))
        .await
        .unwrap();
    let after_submit = next_snapshot(&mut events).await;
    assert_eq!(after_submit.active.len(), 1);
    assert_eq!(fixture.peer.counters().1, baseline + 1);

    // Manual refresh (list_tasks with None) triggers immediate refresh too
    let before_manual = fixture.peer.counters().1;
    let _ = fixture
        .service
        .list_tasks(&fixture.sid, None)
        .await
        .unwrap();
    let after_manual = next_snapshot(&mut events).await;
    assert_eq!(after_manual.active.len(), 1);
    assert_eq!(fixture.peer.counters().1, before_manual + 2); // 1 All + 1 Active refresh
}

#[tokio::test]
async fn tar_status_reads_use_bounded_concurrency_in_same_tick() {
    let fixture = CloudFixture::new().await;
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let _initial = next_snapshot(&mut events).await;

    // Create 8 tar tasks while pausing tar_status
    for i in 0..8 {
        let req_id = format!("123e4567-e89b-42d3-a456-4266141740{i:02}");
        fixture
            .service
            .create_tar_pack(
                &fixture.sid,
                mypikpak_core::cloud::TarCreateInput {
                    request_id: req_id,
                    request: TarPackRequest {
                        action: TarAction::Pack,
                        entry_ids: vec![format!("e-{i}")],
                        origin_folder_id: None,
                        file_name: format!("pack-{i}.tar"),
                    },
                },
            )
            .await
            .unwrap();
    }
    // Drain snapshots from create_tar_pack
    while tokio::time::timeout(Duration::from_millis(50), events.next_event())
        .await
        .is_ok()
    {}

    fixture.peer.pause_tar_status();
    let before = fixture.peer.tar_statuses.load(Relaxed);
    fixture.clock.advance(POLL_INTERVAL_MS);
    tokio::time::timeout(Duration::from_secs(1), async {
        while fixture.peer.tar_status_in_flight.load(Relaxed) < TAR_STATUS_CONCURRENCY {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("all tar status slots must be occupied before the gate opens");
    assert_eq!(
        fixture.peer.tar_status_peak.load(Relaxed),
        TAR_STATUS_CONCURRENCY
    );
    fixture.peer.release_tar_status();
    let tick = next_snapshot(&mut events).await;
    let after = fixture.peer.tar_statuses.load(Relaxed);
    assert_eq!(tick.tar_tasks.len(), 8);
    assert_eq!(after - before, 8);
    const { assert!(TAR_STATUS_CONCURRENCY <= 8) };
}

#[tokio::test]
async fn window_blur_pauses_polling_and_focus_resumes_with_an_immediate_fetch() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Running, 200, 1000)];

    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let initial = next_snapshot(&mut events).await;
    assert_eq!(initial.active.len(), 1);
    let after_sub = fixture.peer.counters().1;

    // Let the loop take its first turn so it parks on the tick timer
    // (a real-time yield; the manual clock itself stays untouched).
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        fixture.clock.waiter_count(),
        1,
        "one loop owns exactly one tick timer"
    );

    // Blur/minimize: past tick deadlines expire without a single request.
    fixture.service.set_window_active(false).await;
    for _ in 0..3 {
        fixture.clock.advance(POLL_INTERVAL_MS);
        no_snapshot(&mut events).await;
    }
    assert_eq!(
        fixture.peer.counters().1,
        after_sub,
        "a hidden/unfocused window must not poll"
    );

    // Focus: exactly one fetch without advancing the clock, then the cadence.
    fixture.service.set_window_active(true).await;
    let resumed = next_snapshot(&mut events).await;
    assert_eq!(resumed.active.len(), 1);
    assert!(
        resumed.polling,
        "a window pause must not flip the user-facing polling flag"
    );
    assert_eq!(fixture.peer.counters().1, after_sub + 1);

    fixture.clock.advance(POLL_INTERVAL_MS - 1);
    no_snapshot(&mut events).await;
    fixture.clock.advance(1);
    let tick = next_snapshot(&mut events).await;
    assert_eq!(tick.active.len(), 1);
    assert_eq!(fixture.peer.counters().1, after_sub + 2);
}

#[tokio::test]
async fn focus_before_the_next_deadline_fetches_immediately_on_the_same_loop() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Running, 200, 1000)];

    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let _initial = next_snapshot(&mut events).await;
    let after_sub = fixture.peer.counters().1;

    // Let the loop park on its original deadline first.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        fixture.clock.waiter_count(),
        1,
        "one loop owns exactly one tick timer"
    );

    // Blur and refocus inside one interval: the parked loop stays the only
    // owner of the cadence; focus adds exactly one immediate fetch.
    fixture.service.set_window_active(false).await;
    fixture.clock.advance(POLL_INTERVAL_MS / 2);
    no_snapshot(&mut events).await;
    assert_eq!(fixture.peer.counters().1, after_sub);
    assert_eq!(
        fixture.clock.waiter_count(),
        1,
        "blur must not destroy the parked tick"
    );

    fixture.service.set_window_active(true).await;
    let resumed = next_snapshot(&mut events).await;
    assert_eq!(resumed.active.len(), 1);
    assert_eq!(fixture.peer.counters().1, after_sub + 1);
    assert_eq!(
        fixture.clock.waiter_count(),
        1,
        "focus must not start a second polling loop"
    );

    // The original deadline still ticks once (+1 request, not +2).
    fixture.clock.advance(POLL_INTERVAL_MS / 2);
    let tick = next_snapshot(&mut events).await;
    assert_eq!(tick.active.len(), 1);
    assert_eq!(fixture.peer.counters().1, after_sub + 2);
}

#[tokio::test]
async fn focus_does_not_resume_polling_the_user_stopped_manually() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Running, 200, 1000)];

    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let _initial = next_snapshot(&mut events).await;
    let after_sub = fixture.peer.counters().1;

    // Blur drains the sleeping loop, then the user stops watching.
    fixture.service.set_window_active(false).await;
    fixture.clock.advance(POLL_INTERVAL_MS);
    no_snapshot(&mut events).await;
    fixture
        .service
        .set_polling(&fixture.sid, false)
        .await
        .unwrap();
    while tokio::time::timeout(Duration::from_millis(200), events.next_event())
        .await
        .is_ok()
    {}

    // Focus must not restart a manually stopped poll.
    fixture.service.set_window_active(true).await;
    for _ in 0..3 {
        fixture.clock.advance(POLL_INTERVAL_MS);
        no_snapshot(&mut events).await;
    }
    assert_eq!(
        fixture.peer.counters().1,
        after_sub,
        "manual stop outranks window focus"
    );
}

#[tokio::test]
async fn lc66_a_task_that_fails_in_the_running_list_ends_once() {
    let fixture = CloudFixture::new().await;
    let server_has = |first: CloudTaskState| {
        fixture.peer.state.lock().unwrap().tasks = vec![
            task("t1", first, 500, 1024),
            // Keeps the loop going, so that a poll follows the failure.
            task("t2", CloudTaskState::Running, 500, 2048),
        ];
    };
    server_has(CloudTaskState::Running);
    let (_, mut notices) = fixture.service.observe_terminal();
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    assert_eq!(next_snapshot(&mut events).await.active.len(), 2);

    server_has(CloudTaskState::Failed);
    fixture.clock.advance(POLL_INTERVAL_MS);
    let failed = next_snapshot(&mut events).await;
    assert_eq!(failed.active.len(), 1);
    assert_eq!(failed.failed_count, 1);
    assert_eq!(failed.finished.len(), 1);
    assert_eq!(failed.finished[0].task_id.0, "t1");
    assert_eq!(failed.finished[0].state, CloudTaskState::Failed);
    let notice = notices.try_recv().unwrap();
    assert_eq!(notice.task_id, "t1");
    assert_eq!(notice.kind, NotificationKind::TaskFailed);

    fixture.clock.advance(POLL_INTERVAL_MS);
    let next = next_snapshot(&mut events).await;
    assert_eq!(next.failed_count, 1, "the next poll adds nothing");
    assert_eq!(next.finished, failed.finished);
    assert!(notices.try_recv().is_err());
}

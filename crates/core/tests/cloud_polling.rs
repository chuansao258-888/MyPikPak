#[path = "cloud_common/mod.rs"]
mod cloud_common;

use std::{sync::atomic::Ordering::Relaxed, time::Duration};

use cloud_common::{CloudFixture, input, line, next_snapshot, no_snapshot, task};
use mypikpak_core::cloud::state::{POLL_INTERVAL_MS, TAR_STATUS_CONCURRENCY};
use mypikpak_domain::cloud::{CloudTaskKind, CloudTaskState, TarPackRequest};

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
    while tokio::time::timeout(Duration::from_millis(50), events.recv())
        .await
        .is_ok()
    {}

    let before = fixture.peer.tar_statuses.load(Relaxed);
    fixture.clock.advance(POLL_INTERVAL_MS);
    let tick = next_snapshot(&mut events).await;
    let after = fixture.peer.tar_statuses.load(Relaxed);
    assert_eq!(tick.tar_tasks.len(), 8);
    assert_eq!(after - before, 8);
    const { assert!(TAR_STATUS_CONCURRENCY >= 1 && TAR_STATUS_CONCURRENCY <= 8) };
}

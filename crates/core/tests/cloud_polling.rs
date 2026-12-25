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
use mypikpak_core::cloud::{
    CloudSubscription, TarCreateInput,
    ports::CloudClearScope,
    state::{POLL_INTERVAL_MS, TAR_STATUS_CONCURRENCY},
};
use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskKind, CloudTaskState, TarAction, TarPackRequest, TarTaskState},
    error::DomainError,
    settings::NotificationKind,
};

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
        fixture
            .service
            .create_tar_pack(&fixture.sid, pack_input(i))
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

fn pack_input(index: usize) -> TarCreateInput {
    TarCreateInput {
        request_id: format!("123e4567-e89b-42d3-a456-4266141740{index:02}"),
        request: TarPackRequest {
            action: TarAction::Pack,
            entry_ids: vec![format!("e-{index}")],
            origin_folder_id: None,
            file_name: format!("pack-{index}.tar"),
        },
    }
}

async fn watch_with_pending_pack(fixture: &CloudFixture) -> CloudSubscription {
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let _initial = next_snapshot(&mut events).await;
    fixture
        .service
        .create_tar_pack(&fixture.sid, pack_input(0))
        .await
        .unwrap();
    let _added = next_snapshot(&mut events).await;
    let refreshed = next_snapshot(&mut events).await;
    assert_eq!(refreshed.tar_tasks.len(), 1);
    assert_eq!(refreshed.tar_tasks[0].state, TarTaskState::Pending);
    events
}

async fn wait_for_paused_tar_status(fixture: &CloudFixture) {
    tokio::time::timeout(Duration::from_secs(1), async {
        while fixture.peer.tar_status_in_flight.load(Relaxed) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the poll must reach the paused tar status read");
}

#[tokio::test]
async fn r2_removal_and_clear_cannot_overtake_a_poll() {
    for scope in [None, Some(CloudClearScope::Active)] {
        let fixture = CloudFixture::new().await;
        let removed_id = CloudTaskId("removed".into());
        fixture.peer.state.lock().unwrap().tasks = vec![
            task("removed", CloudTaskState::Running, 200, 1000),
            task("survives", CloudTaskState::Running, 200, 1000),
        ];
        let mut events = watch_with_pending_pack(&fixture).await;
        let (baseline, mut terminal) = fixture.service.observe_terminal();
        assert!(baseline.is_empty());
        fixture.peer.state.lock().unwrap().tasks[1].state = CloudTaskState::Completed;

        fixture.peer.pause_tar_status();
        let (refreshed, ()) = tokio::join!(fixture.service.refresh(&fixture.sid), async {
            wait_for_paused_tar_status(&fixture).await;
            let mutation = async {
                match scope {
                    Some(scope) => {
                        let count = fixture
                            .service
                            .clear_tasks(&fixture.sid, scope, false)
                            .await?;
                        assert_eq!(count, 1);
                        Ok(())
                    }
                    None => {
                        fixture
                            .service
                            .remove_task(&fixture.sid, &removed_id, false)
                            .await
                    }
                }
            };
            tokio::pin!(mutation);
            tokio::select! {
                biased;
                _ = &mut mutation => panic!("the mutation overtook the in-flight poll"),
                () = std::future::ready(()) => {}
            }
            fixture.peer.release_tar_status();
            mutation.await.unwrap();
        });
        refreshed.unwrap();

        let polled = next_snapshot(&mut events).await;
        assert_eq!(polled.active[0].task_id, removed_id);
        let changed = next_snapshot(&mut events).await;
        assert!(changed.revision > polled.revision);
        assert!(changed.active.is_empty());
        assert_eq!(changed.finished[0].task_id.0, "survives");
        let notice = terminal.try_recv().unwrap();
        assert_eq!(notice.task_id, "survives");
        assert_eq!(notice.kind, NotificationKind::TaskCompleted);

        fixture.clock.advance(POLL_INTERVAL_MS);
        let next = next_snapshot(&mut events).await;
        assert!(next.active.is_empty());
        assert!(next.unresolved.is_empty());
        assert_eq!(next.completed_count, 1);
        assert!(terminal.try_recv().is_err());
    }
}

#[tokio::test]
async fn r3_sign_out_during_tar_status_suppresses_snapshot_and_notice() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Running, 200, 1000)];
    let mut events = watch_with_pending_pack(&fixture).await;
    let (baseline, mut terminal) = fixture.service.observe_terminal();
    assert!(baseline.is_empty());
    fixture.peer.state.lock().unwrap().tasks[0].state = CloudTaskState::Completed;

    fixture.peer.pause_tar_status();
    let (refreshed, ()) = tokio::join!(fixture.service.refresh(&fixture.sid), async {
        wait_for_paused_tar_status(&fixture).await;
        fixture.logout().await;
        fixture.peer.release_tar_status();
    });
    assert_eq!(refreshed, Err(DomainError::SessionChanged));
    no_snapshot(&mut events).await;
    assert!(terminal.try_recv().is_err());
    assert!(fixture.service.observe_terminal().0.is_empty());
}

#[tokio::test]
async fn r4_retry_counts_only_the_current_finished_row() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Running, 200, 1000)];
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let _initial = next_snapshot(&mut events).await;

    for (state, counts) in [
        (CloudTaskState::Failed, (0, 1)),
        (CloudTaskState::Running, (0, 0)),
        (CloudTaskState::Completed, (1, 0)),
    ] {
        fixture.peer.state.lock().unwrap().tasks[0].state = state;
        fixture.service.refresh(&fixture.sid).await.unwrap();
        let snapshot = next_snapshot(&mut events).await;
        assert_eq!((snapshot.completed_count, snapshot.failed_count), counts);
        if state.is_active() {
            assert!(snapshot.finished.is_empty());
            assert_eq!(snapshot.active[0].task_id.0, "t1");
        } else {
            assert_eq!(snapshot.finished.len(), 1);
            assert_eq!(snapshot.finished[0].state, state);
        }
    }
}

#[tokio::test]
async fn r5_evicted_rows_do_not_count_and_removing_a_retained_row_reduces_the_count() {
    let fixture = CloudFixture::new().await;
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let _initial = next_snapshot(&mut events).await;
    let finished_limit = 256;

    // The row at the end of a full list is the one that leaves next.
    let mut oldest = None;
    // Watch small batches so only a few active pages are needed at a time.
    for first in (0..=finished_limit).step_by(16) {
        let end = (first + 16).min(finished_limit + 1);
        fixture.peer.state.lock().unwrap().tasks.extend(
            (first..end)
                .map(|index| task(&format!("t{index}"), CloudTaskState::Running, 200, 1000)),
        );
        fixture.service.refresh(&fixture.sid).await.unwrap();
        assert_eq!(next_snapshot(&mut events).await.active.len(), end - first);
        for record in &mut fixture.peer.state.lock().unwrap().tasks[first..end] {
            record.state = CloudTaskState::Completed;
        }
        fixture.service.refresh(&fixture.sid).await.unwrap();
        let settled = next_snapshot(&mut events).await;
        let retained = end.min(finished_limit);
        assert_eq!(settled.finished.len(), retained);
        assert_eq!(settled.completed_count as usize, retained);
        if end == finished_limit {
            oldest = settled.finished.last().map(|task| task.task_id.0.clone());
        }
    }

    for (id, count) in [
        (oldest.expect("a full list"), finished_limit),
        (format!("t{finished_limit}"), finished_limit - 1),
    ] {
        fixture
            .service
            .remove_task(&fixture.sid, &CloudTaskId(id), false)
            .await
            .unwrap();
        let removed = next_snapshot(&mut events).await;
        assert_eq!(removed.completed_count as usize, count);
        assert_eq!(removed.finished.len(), count);
    }
}

#[tokio::test]
async fn r8_poll_keeps_a_pack_added_while_its_tar_reads_are_paused() {
    let fixture = CloudFixture::new().await;
    let mut events = watch_with_pending_pack(&fixture).await;
    for task in fixture.peer.state.lock().unwrap().tar.values_mut() {
        task.state = TarTaskState::Running;
    }

    fixture.peer.pause_tar_status();
    let (refreshed, ()) = tokio::join!(fixture.service.refresh(&fixture.sid), async {
        wait_for_paused_tar_status(&fixture).await;
        let create = fixture.service.create_tar_pack(&fixture.sid, pack_input(1));
        tokio::pin!(create);
        let added = tokio::select! {
            snapshot = next_snapshot(&mut events) => snapshot,
            _ = &mut create => panic!("pack creation finished before the paused poll"),
        };
        assert_eq!(added.tar_tasks.len(), 2);
        let added_id = &added.tar_tasks[1].operation_id;

        fixture.peer.release_tar_status();
        let polled = next_snapshot(&mut events).await;
        assert_eq!(polled.tar_tasks.len(), 2);
        assert_eq!(polled.tar_tasks[0].state, TarTaskState::Running);
        assert_eq!(&polled.tar_tasks[1].operation_id, added_id);
        assert_eq!(polled.tar_tasks[1].state, TarTaskState::Pending);
        assert_eq!(&create.await.unwrap().operation_id, added_id);
    });
    refreshed.unwrap();
}

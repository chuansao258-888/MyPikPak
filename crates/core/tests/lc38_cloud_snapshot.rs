#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "cloud_common/mod.rs"]
mod cloud_common;

use cloud_common::{CloudFixture, next_snapshot, no_snapshot, task};
use mypikpak_core::cloud::{
    CloudSnapshot,
    ports::CloudClearScope,
    state::{POLL_INTERVAL_MS, SUBSCRIPTION_BUFFER},
};
use mypikpak_core::transfers::ports::Clock as _;
use mypikpak_domain::cloud::{CloudTaskId, CloudTaskState};

#[tokio::test]
async fn lc38_remove_task_and_clear_publish_a_newer_revision() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![
        task("t1", CloudTaskState::Queued, 0, 1024),
        task("t2", CloudTaskState::Running, 250, 2048),
    ];
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let initial = next_snapshot(&mut events).await;
    assert_eq!(initial.active.len(), 2);

    fixture
        .service
        .remove_task(&fixture.sid, &CloudTaskId("t1".into()), false)
        .await
        .unwrap();
    let after_remove = next_snapshot(&mut events).await;
    assert!(
        after_remove.revision > initial.revision,
        "remove must publish a newer revision"
    );
    assert!(
        after_remove
            .active
            .iter()
            .all(|task| task.task_id.0 != "t1")
    );

    fixture
        .service
        .clear_tasks(&fixture.sid, CloudClearScope::All, false)
        .await
        .unwrap();
    let after_clear = next_snapshot(&mut events).await;
    assert!(
        after_clear.revision > after_remove.revision,
        "clear must publish a newer revision"
    );
    assert!(after_clear.active.is_empty());
}

#[tokio::test]
async fn lc38_full_subscriber_buffer_keeps_the_newest_snapshot() {
    let fixture = CloudFixture::new().await;
    let mut events = fixture.subscribe().await;
    let boot = next_snapshot(&mut events).await;
    let initial = next_snapshot(&mut events).await;
    let base = initial.revision;
    assert!(base > boot.revision);

    // Publish more snapshots than the subscriber buffer holds while the
    // subscriber reads none.
    let pushes = SUBSCRIPTION_BUFFER + 2;
    for index in 0..pushes {
        fixture
            .service
            .set_polling(&fixture.sid, index % 2 == 0)
            .await
            .unwrap();
    }
    let newest_revision = base + pushes as u64;

    let mut drained = Vec::new();
    for _ in 0..SUBSCRIPTION_BUFFER {
        drained.push(next_snapshot(&mut events).await);
    }
    no_snapshot(&mut events).await;
    let newest = drained.last().unwrap();
    assert_eq!(
        newest.revision, newest_revision,
        "a full buffer must keep the newest snapshot"
    );
    assert_eq!(newest.polling, (pushes - 1).is_multiple_of(2));
}

#[tokio::test]
async fn ui64_finished_tasks_stay_in_the_snapshot_newest_first_until_they_are_removed() {
    let fixture = CloudFixture::new().await;
    let server_has = |first: CloudTaskState, second: CloudTaskState| {
        fixture.peer.state.lock().unwrap().tasks =
            vec![task("t1", first, 500, 1024), task("t2", second, 500, 2048)];
    };
    let ends = |snapshot: &CloudSnapshot| {
        snapshot
            .finished
            .iter()
            .map(|task| (task.task_id.0.clone(), task.completed_at_ms))
            .collect::<Vec<_>>()
    };
    server_has(CloudTaskState::Running, CloudTaskState::Running);
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    assert!(next_snapshot(&mut events).await.finished.is_empty());

    server_has(CloudTaskState::Completed, CloudTaskState::Running);
    fixture.clock.advance(POLL_INTERVAL_MS);
    let first = next_snapshot(&mut events).await;
    let first_end = fixture.clock.unix_ms();
    assert_eq!(ends(&first), [("t1".to_owned(), Some(first_end))]);

    server_has(CloudTaskState::Completed, CloudTaskState::Completed);
    fixture.clock.advance(POLL_INTERVAL_MS);
    let second = next_snapshot(&mut events).await;
    assert_eq!(
        ends(&second),
        [
            ("t2".to_owned(), Some(first_end + POLL_INTERVAL_MS)),
            ("t1".to_owned(), Some(first_end)),
        ]
    );
    assert_eq!(second.completed_count, 2);

    fixture
        .service
        .remove_task(&fixture.sid, &CloudTaskId("t2".into()), false)
        .await
        .unwrap();
    let removed = next_snapshot(&mut events).await;
    assert_eq!(ends(&removed), [("t1".to_owned(), Some(first_end))]);
    assert_eq!(removed.completed_count, 1);

    fixture
        .service
        .clear_tasks(&fixture.sid, CloudClearScope::Completed, false)
        .await
        .unwrap();
    let cleared = next_snapshot(&mut events).await;
    assert!(cleared.finished.is_empty());
    assert_eq!(cleared.completed_count, 0);
}

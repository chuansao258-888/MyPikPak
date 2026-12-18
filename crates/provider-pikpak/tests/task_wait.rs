#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::{Fake, drive, resp, task, task_batch};
use mypikpak_core::drive::DriveRemote;
use mypikpak_domain::drive::{EntryId, MutationOutcome};
use serde_json::json;
use std::time::Duration;

#[tokio::test]
async fn task_phase_unknown_keeps_polling_until_the_limit() {
    let mut responses = vec![task_batch("task-u")];
    responses.extend(
        (0..17)
            .map(|index| {
                if index % 2 == 0 {
                    task("PHASE_TYPE_UNKNOW")
                } else {
                    task("PHASE_TYPE_TELEPORTING")
                }
            })
            .collect::<Vec<_>>(),
    );
    let fake = Fake::ok(responses);
    let (d, delays) = drive(fake.clone());
    let results = tokio::time::timeout(
        Duration::from_secs(5),
        d.move_entries(
            &"acct".into(),
            &[EntryId("a".into())],
            Some(&EntryId("t".into())),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    // PV-02: `Unknown` never counts as success; the 60 s budget ends the wait.
    assert_eq!(results[0].outcome, MutationOutcome::Unknown);
    assert_eq!(delays.lock().unwrap().iter().sum::<u64>(), 60_000);
    assert_eq!(fake.count(), 18);
}

#[tokio::test]
async fn task_poll_read_errors_are_retried_as_reads() {
    let fake = Fake::ok(vec![
        task_batch("task-r"),
        resp(503, json!({"error":"temporarily_unavailable"})),
        task("PHASE_TYPE_PENDING"),
        task("PHASE_TYPE_COMPLETE"),
    ]);
    let (d, delays) = drive(fake.clone());
    let results = tokio::time::timeout(
        Duration::from_secs(5),
        d.move_entries(
            &"acct".into(),
            &[EntryId("a".into())],
            Some(&EntryId("t".into())),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    // 100 ms comes from the read-retry backoff, 300 ms from the first poll interval (BRW-B13).
    assert_eq!(&*delays.lock().unwrap(), &[100, 300]);
    assert_eq!(fake.count(), 4);
    for request in &fake.requests()[1..] {
        assert_eq!(request.path, "/drive/v1/tasks");
        assert_eq!(request.segments, vec!["task-r".to_string()]);
    }
}

#[tokio::test]
async fn retry_policy_task_wait_wait_for_task() {
    // BE-R2/P2R-05 parity: the task poll runs through run_poller_with_state;
    // attempts (17 polls), the 300 ms doubling-to-5 s schedule capped at the
    // 60 s budget, and the transient-only predicate are pinned.
    let mut responses = vec![task_batch("task-p")];
    responses.extend((0..17).map(|_| task("PHASE_TYPE_RUNNING")));
    let fake = Fake::ok(responses);
    let (d, delays) = drive(fake.clone());
    let results = tokio::time::timeout(
        Duration::from_secs(5),
        d.move_entries(
            &"acct".into(),
            &[EntryId("a".into())],
            Some(&EntryId("t".into())),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Unknown);
    assert_eq!(
        &*delays.lock().unwrap(),
        &[
            300, 600, 1_200, 2_400, 4_800, 5_000, 5_000, 5_000, 5_000, 5_000, 5_000, 5_000, 5_000,
            5_000, 5_000, 700
        ]
    );
    assert_eq!(fake.count(), 18, "one submit plus 17 polls");

    // A non-transient read error ends the wait at once, with no sleep.
    let fake = Fake::ok(vec![
        task_batch("task-q"),
        resp(401, json!({"error": "unauthenticated"})),
    ]);
    let (d, delays) = drive(fake.clone());
    let results = tokio::time::timeout(
        Duration::from_secs(5),
        d.move_entries(
            &"acct".into(),
            &[EntryId("a".into())],
            Some(&EntryId("t".into())),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Unknown);
    assert_eq!(fake.count(), 2, "one submit plus one poll");
    assert!(delays.lock().unwrap().is_empty());
}

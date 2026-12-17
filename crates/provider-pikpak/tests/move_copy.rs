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
use mypikpak_domain::error::DomainError;
use serde_json::json;
use std::time::Duration;

fn scope() -> mypikpak_domain::session::AccountScope {
    "acct".into()
}

#[tokio::test]
async fn move_returns_after_task_completes() {
    let fake = Fake::ok(vec![task_batch("task-9"), task("PHASE_TYPE_COMPLETE")]);
    let (d, delays) = drive(fake.clone());
    let ids = [EntryId("a".into()), EntryId("b".into())];
    let results = d
        .move_entries(&scope(), &ids, Some(&EntryId("t".into())))
        .await
        .unwrap();
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    assert!(
        delays.lock().unwrap().is_empty(),
        "completes without sleeping"
    );
    let requests = fake.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/drive/v1/files:batchMove");
    assert_eq!(
        requests[0].body,
        Some(json!({"ids": ["a", "b"], "to": {"parent_id": "t"}}))
    );
    assert_eq!(requests[1].method, "GET");
    assert_eq!(requests[1].path, "/drive/v1/tasks");
    assert_eq!(requests[1].segments, vec!["task-9".to_string()]);
}

#[tokio::test]
async fn move_task_error_marks_items_failed() {
    // PV-15: a single-id batch may report the task ERROR as definite Failed.
    let fake = Fake::ok(vec![task_batch("task-9"), task("PHASE_TYPE_ERROR")]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into())];
    let results = d
        .move_entries(&scope(), &ids, Some(&EntryId("t".into())))
        .await
        .unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Failed);
    assert_eq!(results[0].receipt, None);
    assert_eq!(results[0].code.as_deref(), Some("task_error"));
}

#[tokio::test]
async fn multi_id_task_error_is_unknown() {
    // PV-15: the task object carries no per-item results, so a multi-id
    // batch whose task ends in ERROR stays Unknown, never Failed.
    let fake = Fake::ok(vec![task_batch("task-9"), task("PHASE_TYPE_ERROR")]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into()), EntryId("b".into())];
    let results = d
        .move_entries(&scope(), &ids, Some(&EntryId("t".into())))
        .await
        .unwrap();
    assert!(
        results
            .iter()
            .all(|item| item.outcome == MutationOutcome::Unknown)
    );
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn move_task_timeout_is_unknown_after_60s_with_exact_delays() {
    let mut responses = vec![task_batch("task-9")];
    responses.extend((0..17).map(|_| task("PHASE_TYPE_RUNNING")));
    let fake = Fake::ok(responses);
    let (d, delays) = drive(fake.clone());
    let ids = [EntryId("a".into())];
    let results = tokio::time::timeout(
        Duration::from_secs(5),
        d.move_entries(&scope(), &ids, Some(&EntryId("t".into()))),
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
    // BRW-B13: first poll after 300 ms (doubling to 5 s, same 60 s budget).
    assert_eq!(fake.count(), 18, "one submit plus 17 polls");
}

#[tokio::test]
async fn move_to_root_uses_empty_parent_id() {
    let fake = Fake::ok(vec![task_batch("task-9"), task("PHASE_TYPE_COMPLETE")]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into())];
    let results = d.move_entries(&scope(), &ids, None).await.unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(
        fake.requests()[0].body,
        Some(json!({"ids": ["a"], "to": {"parent_id": ""}}))
    );
}

#[tokio::test]
async fn copy_uses_batch_copy_and_waits() {
    let fake = Fake::ok(vec![task_batch("task-7"), task("PHASE_TYPE_COMPLETE")]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into()), EntryId("b".into())];
    let results = d
        .copy_entries(&scope(), &ids, Some(&EntryId("t".into())))
        .await
        .unwrap();
    assert!(
        results
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    let requests = fake.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/drive/v1/files:batchCopy");
    assert_eq!(
        requests[0].query,
        vec![("unzip_password".to_owned(), String::new())]
    );
    assert_eq!(
        requests[0].body,
        Some(json!({"ids": ["a", "b"], "to": {"parent_id": "t"}, "with": []}))
    );
    assert_eq!(requests[1].segments, vec!["task-7".to_string()]);
}

#[tokio::test]
async fn batch_is_split_at_100_and_stops_after_an_ambiguous_chunk() {
    let ids: Vec<EntryId> = (0..150)
        .map(|index| EntryId(format!("id{index}")))
        .collect();
    let fake = Fake::ok(vec![resp(500, json!({"error":"internal"}))]);
    let (d, delays) = drive(fake.clone());
    let results = d.move_entries(&scope(), &ids, None).await.unwrap();
    assert_eq!(results.len(), 150);
    assert_eq!(fake.count(), 1, "the second chunk must not be sent");
    assert!(delays.lock().unwrap().is_empty());
    // Chunks keep the input order: 100 ambiguous, then the un-sent rest.
    for (index, item) in results.iter().enumerate() {
        assert_eq!(item.entry_id, ids[index]);
        if index < 100 {
            assert_eq!(item.outcome, MutationOutcome::Unknown, "id {index}");
        } else {
            assert_eq!(item.outcome, MutationOutcome::Failed, "id {index}");
            assert_eq!(item.code.as_deref(), Some("not_sent"));
        }
    }
    // A successful first chunk still allows the second chunk to be sent once.
    let fake = Fake::ok(vec![
        task_batch("task-1"),
        task("PHASE_TYPE_COMPLETE"),
        task_batch("task-2"),
        task("PHASE_TYPE_COMPLETE"),
    ]);
    let (d, _delays) = drive(fake.clone());
    let results = d.move_entries(&scope(), &ids, None).await.unwrap();
    assert_eq!(results.len(), 150);
    assert!(
        results
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    assert_eq!(fake.count(), 4);
    let second = &fake.requests()[2];
    assert_eq!(
        second.body,
        Some(
            json!({"ids": (100..150).map(|i| format!("id{i}")).collect::<Vec<_>>(),
                    "to": {"parent_id": ""}})
        )
    );
}

#[tokio::test]
async fn later_chunk_definite_error_keeps_earlier_results() {
    // PV-16: a definite 4xx on a later chunk must not drop the earlier
    // chunks' successes (a replay would repeat the copy).
    let ids: Vec<EntryId> = (0..250)
        .map(|index| EntryId(format!("id{index}")))
        .collect();
    let fake = Fake::ok(vec![
        task_batch("task-1"),
        task("PHASE_TYPE_COMPLETE"),
        resp(400, json!({"error":"file_invalid_target","error_code":3})),
    ]);
    let (d, _delays) = drive(fake.clone());
    let results = d
        .copy_entries(&scope(), &ids, Some(&EntryId("t".into())))
        .await
        .unwrap();
    assert_eq!(results.len(), 250);
    assert_eq!(fake.count(), 3, "the third chunk is never sent");
    for (index, item) in results.iter().enumerate() {
        assert_eq!(item.entry_id, ids[index]);
        if index < 100 {
            assert_eq!(item.outcome, MutationOutcome::Succeeded, "id {index}");
        } else if index < 200 {
            assert_eq!(item.outcome, MutationOutcome::Failed, "id {index}");
            assert_eq!(item.code.as_deref(), Some("invalid_input"));
        } else {
            assert_eq!(item.outcome, MutationOutcome::Failed, "id {index}");
            assert_eq!(item.code.as_deref(), Some("not_sent"));
        }
    }
}

#[tokio::test]
async fn first_chunk_definite_error_is_returned() {
    // PV-16: with nothing committed yet, a definite error stays an error.
    let ids: Vec<EntryId> = (0..250)
        .map(|index| EntryId(format!("id{index}")))
        .collect();
    let fake = Fake::ok(vec![resp(404, json!({"error":"file_not_found"}))]);
    let (d, _delays) = drive(fake.clone());
    assert_eq!(
        d.copy_entries(&scope(), &ids, Some(&EntryId("t".into())))
            .await,
        Err(DomainError::DriveNotFound)
    );
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn single_id_task_error_is_failed() {
    // PV-15: single-id batch with a task ERROR is a definite Failed item.
    let fake = Fake::ok(vec![task_batch("task-s"), task("PHASE_TYPE_ERROR")]);
    let (d, _delays) = drive(fake.clone());
    let results = d
        .copy_entries(&scope(), &[EntryId("a".into())], Some(&EntryId("t".into())))
        .await
        .unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Failed);
    assert_eq!(results[0].code.as_deref(), Some("task_error"));
}

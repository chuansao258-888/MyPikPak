#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use std::sync::Arc;

use common::{ACCOUNT, accepted_item, insert, open_store, request, task};
use mypikpak_core::transfers::ports::{InsertOutcome, StorageError, TransferStore};
use mypikpak_domain::drive::EntryId;
use mypikpak_domain::transfers::{RequestItem, RequestItemOutcome, TransferId};

#[test]
fn replay_returns_original_ids_and_items() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    let record = request(
        "req-1",
        "digest-1",
        vec![accepted_item("e1", "t1"), accepted_item("e2", "t2")],
    );
    let tasks = vec![task("t1", "req-1", "e1"), task("t2", "req-1", "e2")];
    insert(&store, &record, &tasks);

    let outcome = store.insert_request_and_tasks(&record, &tasks).unwrap();
    let replayed = match outcome {
        InsertOutcome::Replayed(replayed) => replayed,
        other => panic!("expected replay, got {other:?}"),
    };
    assert_eq!(replayed.request_digest, "digest-1");
    assert_eq!(replayed.items.len(), 2);
    assert_eq!(replayed.items[0].transfer_id, Some(TransferId("t1".into())));
    assert_eq!(store.load_account(ACCOUNT).unwrap().len(), 2);
}

#[test]
fn replay_after_reopen_returns_original_ids() {
    let dir = tempfile::tempdir().unwrap();
    let record = request("req-1", "digest-1", vec![accepted_item("e1", "t1")]);
    let tasks = vec![task("t1", "req-1", "e1")];
    {
        let store = open_store(&dir);
        insert(&store, &record, &tasks);
    }
    let store = open_store(&dir);
    let outcome = store.insert_request_and_tasks(&record, &tasks).unwrap();
    assert!(matches!(outcome, InsertOutcome::Replayed(_)));
    assert_eq!(store.load_account(ACCOUNT).unwrap().len(), 1);
}

#[test]
fn digest_mismatch_is_a_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    let record = request("req-1", "digest-1", vec![accepted_item("e1", "t1")]);
    insert(&store, &record, &[task("t1", "req-1", "e1")]);
    let changed = request("req-1", "digest-2", vec![accepted_item("e1", "t1")]);
    let outcome = store
        .insert_request_and_tasks(&changed, &[task("t1", "req-1", "e1")])
        .unwrap();
    assert!(matches!(outcome, InsertOutcome::Conflict));
    assert_eq!(store.load_account(ACCOUNT).unwrap().len(), 1);
}

#[test]
fn cross_account_request_keys_are_independent() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    let record_a = request("req-1", "digest-a", vec![accepted_item("e1", "t-a")]);
    insert(&store, &record_a, &[task("t-a", "req-1", "e1")]);

    let mut record_b = request("req-1", "digest-b", vec![accepted_item("e1", "t-b")]);
    record_b.account_scope = "synthetic-b".to_string();
    let mut task_b = task("t-b", "req-1", "e1");
    task_b.account_scope = "synthetic-b".to_string();
    let outcome = store
        .insert_request_and_tasks(&record_b, &[task_b])
        .unwrap();
    assert!(matches!(outcome, InsertOutcome::Inserted));
    assert_eq!(store.load_account(ACCOUNT).unwrap().len(), 1);
    assert_eq!(store.load_account("synthetic-b").unwrap().len(), 1);
}

#[test]
fn rejected_items_persist_and_replay_stably() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    let record = request(
        "req-1",
        "digest-1",
        vec![
            accepted_item("e1", "t1"),
            RequestItem {
                item_key: "folder-1\u{1f}".into(),
                source_entry_id: EntryId("folder-1".into()),
                outcome: RequestItemOutcome::Rejected,
                transfer_id: None,
                error_code: Some("empty_folder".into()),
            },
        ],
    );
    insert(&store, &record, &[task("t1", "req-1", "e1")]);
    let found = store.find_request(ACCOUNT, "req-1").unwrap().unwrap();
    assert_eq!(found.items.len(), 2);
    let replayed = store.insert_request_and_tasks(&record, &[]).unwrap();
    let replayed = match replayed {
        InsertOutcome::Replayed(replayed) => replayed,
        other => panic!("expected replay, got {other:?}"),
    };
    assert_eq!(replayed.items.len(), 2);
    assert!(
        replayed
            .items
            .iter()
            .any(|item| item.error_code.as_deref() == Some("empty_folder"))
    );
}

#[test]
fn duplicate_request_item_rolls_back_whole_insert() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    let record = request(
        "req-1",
        "digest-1",
        vec![accepted_item("e1", "t1"), accepted_item("e1", "t2")],
    );
    let duplicate = vec![task("t1", "req-1", "e1"), task("t2", "req-1", "e1")];
    assert!(matches!(
        store.insert_request_and_tasks(&record, &duplicate),
        Err(StorageError::Failed)
    ));
    assert!(store.find_request(ACCOUNT, "req-1").unwrap().is_none());
    assert!(store.load_account(ACCOUNT).unwrap().is_empty());
}

#[test]
fn concurrent_writes_are_serialized() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(open_store(&dir));
    let mut handles = Vec::new();
    for index in 0..8 {
        let store = Arc::clone(&store);
        handles.push(std::thread::spawn(move || {
            let request_id = format!("req-{index}");
            let transfer_id = format!("t-{index}");
            let record = request(
                &request_id,
                &format!("digest-{index}"),
                vec![accepted_item("e1", &transfer_id)],
            );
            store
                .insert_request_and_tasks(&record, &[task(&transfer_id, &request_id, "e1")])
                .unwrap();
        }));
    }
    for handle in handles {
        handle.join().unwrap();
    }
    assert_eq!(store.load_account(ACCOUNT).unwrap().len(), 8);
}

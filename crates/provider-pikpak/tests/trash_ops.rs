mod common;

use common::{Fake, clocked, drive, query_value, resp, task, task_batch};
use mypikpak_core::trash::TrashRemote;
use mypikpak_domain::{
    drive::{EntryId, EntryKind, FilterCategory, MutationOutcome, SortDirection},
    error::DomainError,
    trash::{EmptyOutcome, RestoreOutcome, TrashEntry},
};
use mypikpak_provider_pikpak::TransportError;
use serde_json::json;
use std::time::Duration;

fn scope() -> mypikpak_domain::session::AccountScope {
    "acct".into()
}

fn trashed_file(id: &str, parent: &str, deleted: &str) -> serde_json::Value {
    json!({"id": id, "name": id, "kind": "drive#file", "mime_type": "text/plain",
           "size": "10", "trashed": true, "delete_time": deleted, "parent_id": parent})
}

#[tokio::test]
async fn trash_move_waits_for_the_task() {
    let fake = Fake::ok(vec![task_batch("task-tr"), task("PHASE_TYPE_COMPLETE")]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into()), EntryId("b".into())];
    let results = d.move_to_trash(&scope(), &ids).await.unwrap();
    assert!(
        results
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    let requests = fake.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/drive/v1/files:batchTrash");
    assert_eq!(requests[0].body, Some(json!({"ids": ["a", "b"]})));
    assert_eq!(requests[1].segments, vec!["task-tr".to_string()]);
}

#[tokio::test]
async fn trash_list_filters_and_pages_and_rejects_duplicate_tokens() {
    let fake = Fake::ok(vec![
        resp(
            200,
            json!({"files": [trashed_file("a", "p", "2026-02-01T00:00:00Z")],
                   "next_page_token": "T+1"}),
        ),
        resp(
            200,
            json!({"files": [trashed_file("b", "", "2026-02-02T00:00:00Z")],
                   "next_page_token": "T+2"}),
        ),
        resp(200, json!({"files": [], "next_page_token": "T+2"})),
    ]);
    let (d, _delays) = drive(fake.clone());
    let query = mypikpak_domain::trash::TrashListQuery {
        filter_category: FilterCategory::File,
        ..Default::default()
    };
    let page = d.list_trash(&scope(), &query).await.unwrap();
    assert_eq!(
        page.items[0],
        TrashEntry {
            id: EntryId("a".into()),
            name: "a".into(),
            kind: EntryKind::File,
            category: mypikpak_domain::drive::EntryCategory::Doc,
            size_bytes: Some(10),
            deleted_at: Some("2026-02-01T00:00:00Z".into()),
            original_parent_id: Some(EntryId("p".into())),
            original_path_label: "全部文件".into(),
            retention_label: None,
        }
    );
    assert_eq!(page.next_cursor.as_deref(), Some("T+1"));
    let second = d
        .list_trash(
            &scope(),
            &mypikpak_domain::trash::TrashListQuery {
                cursor: Some("T+1".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(second.next_cursor.as_deref(), Some("T+2"));
    let duplicate = d
        .list_trash(
            &scope(),
            &mypikpak_domain::trash::TrashListQuery {
                cursor: Some("T+2".into()),
                ..Default::default()
            },
        )
        .await;
    assert_eq!(duplicate, Err(DomainError::DriveInvalidResponse));
    let requests = fake.requests();
    for request in &requests {
        assert_eq!(query_value(request, "parent_id"), Some("*"));
        assert_eq!(query_value(request, "limit"), Some("100"));
        assert_eq!(
            query_value(request, "filters"),
            Some(r#"{"trashed":{"eq":true},"phase":{"eq":"PHASE_TYPE_COMPLETE"}}"#)
        );
    }
    assert_eq!(query_value(&requests[0], "page_token"), None);
    assert_eq!(query_value(&requests[1], "page_token"), Some("T+1"));
    assert_eq!(query_value(&requests[2], "page_token"), Some("T+2"));
}

#[tokio::test]
async fn trash_restore_to_original_parent() {
    let fake = Fake::ok(vec![
        resp(200, trashed_file("a", "p", "2026-02-01T00:00:00Z")),
        resp(
            200,
            json!({"id": "p", "name": "P", "kind": "drive#folder", "parent_id": ""}),
        ),
        task_batch("task-rs"),
        task("PHASE_TYPE_COMPLETE"),
    ]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into())];
    let outcome = d.restore_entries(&scope(), &ids, None).await.unwrap();
    match &outcome {
        RestoreOutcome::Restored(results) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded)
        }
        RestoreOutcome::OriginalParentMissing { .. } => panic!("parent exists"),
    }
    let requests = fake.requests();
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[2].method, "POST");
    assert_eq!(requests[2].path, "/drive/v1/files:batchUntrash");
    assert_eq!(requests[2].body, Some(json!({"ids": ["a"]})));
}

#[tokio::test]
async fn trash_restore_missing_parent_maps() {
    let fake = Fake::ok(vec![
        resp(200, trashed_file("a", "gone", "2026-02-01T00:00:00Z")),
        resp(404, json!({"error": "file_not_found"})),
    ]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into())];
    let outcome = d.restore_entries(&scope(), &ids, None).await.unwrap();
    assert_eq!(
        outcome,
        RestoreOutcome::OriginalParentMissing {
            missing_ids: ids.to_vec(),
            original_path_label: "全部文件".into(),
        }
    );
    // The write must not be sent once the original parent is gone.
    assert_eq!(fake.count(), 2);
    assert!(fake.requests().iter().all(|r| r.method == "GET"));
}

#[tokio::test]
async fn delete_permanently_waits_and_reports_items() {
    let fake = Fake::ok(vec![task_batch("task-del"), task("PHASE_TYPE_COMPLETE")]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into()), EntryId("b".into())];
    let results = d.delete_permanently(&scope(), &ids).await.unwrap();
    assert!(
        results
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    assert_eq!(results[0].entry_id, EntryId("a".into()));
    let requests = fake.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/drive/v1/files:batchDelete");
    assert_eq!(requests[0].body, Some(json!({"ids": ["a", "b"]})));
    assert_eq!(requests[1].path, "/drive/v1/tasks");
    assert_eq!(requests[1].segments, vec!["task-del".to_string()]);
}

#[tokio::test]
async fn empty_trash_sends_exactly_one_patch_and_is_never_retried() {
    let fake = Fake::ok(vec![task_batch("task-e"), task("PHASE_TYPE_COMPLETE")]);
    let (d, delays) = drive(fake.clone());
    let outcome = tokio::time::timeout(Duration::from_secs(5), d.empty_trash(&scope()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        outcome,
        EmptyOutcome {
            deleted_total_count: None
        }
    );
    let requests = fake.requests();
    let patches = requests.iter().filter(|r| r.method == "PATCH").count();
    assert_eq!(patches, 1);
    assert_eq!(requests[0].path, "/drive/v1/files/trash:empty");
    assert_eq!(requests[0].body, Some(json!({})));
    assert!(delays.lock().unwrap().is_empty());

    // A 5xx on the single PATCH is never resent.
    let fake = Fake::ok(vec![resp(503, json!({"error":"internal"}))]);
    let (delays, clock) = clocked();
    let d = mypikpak_provider_pikpak::PikPakDrive::with_sleeper(fake.clone(), clock);
    assert_eq!(
        d.empty_trash(&scope()).await,
        Err(DomainError::MutationUnknown)
    );
    assert_eq!(fake.count(), 1);
    assert!(delays.lock().unwrap().is_empty());

    // A task ERROR covers many items and may be partly done: ambiguous
    // (PV2-10), settled by re-observation, and it never sends a second PATCH.
    let fake = Fake::ok(vec![task_batch("task-f"), task("PHASE_TYPE_ERROR")]);
    let (d, _delays) = drive(fake.clone());
    assert_eq!(
        d.empty_trash(&scope()).await,
        Err(DomainError::MutationUnknown)
    );
    assert_eq!(
        fake.requests()
            .iter()
            .filter(|r| r.method == "PATCH")
            .count(),
        1
    );
}

#[tokio::test]
async fn empty_trash_ambiguous_on_5xx() {
    let fake = Fake::ok(vec![resp(502, json!({"error":"bad_gateway"}))]);
    let (d, _delays) = drive(fake.clone());
    assert_eq!(
        d.empty_trash(&scope()).await,
        Err(DomainError::MutationUnknown)
    );
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn trash_list_sorts_by_deleted_time_desc_then_id() {
    // Supports the paging assertion above; ordering stays client-side.
    let fake = Fake::ok(vec![resp(
        200,
        json!({"files": [
            trashed_file("b", "p", "2026-02-01T00:00:00Z"),
            trashed_file("a", "p", "2026-02-02T00:00:00Z"),
        ], "next_page_token": ""}),
    )]);
    let (d, _delays) = drive(fake.clone());
    let page = d
        .list_trash(
            &scope(),
            &mypikpak_domain::trash::TrashListQuery {
                sort_direction: SortDirection::Desc,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(page.items[0].id, EntryId("a".into()));
    assert_eq!(page.next_cursor, None);
}

#[tokio::test]
async fn restore_to_target_untrashes_then_moves() {
    // PV-14: confirm the target, batchUntrash, then batchMove the restored
    // items to the target; success is only reported after both steps.
    let fake = Fake::ok(vec![
        resp(200, json!({"id": "t", "name": "T", "kind": "drive#folder"})),
        task_batch("task-u"),
        task("PHASE_TYPE_COMPLETE"),
        task_batch("task-m"),
        task("PHASE_TYPE_COMPLETE"),
    ]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into())];
    let outcome = d
        .restore_entries(&scope(), &ids, Some(&EntryId("t".into())))
        .await
        .unwrap();
    match &outcome {
        RestoreOutcome::Restored(results) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded)
        }
        RestoreOutcome::OriginalParentMissing { .. } => panic!("target given"),
    }
    let requests = fake.requests();
    assert_eq!(requests.len(), 5);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].segments, vec!["t".to_string()]);
    assert_eq!(requests[1].path, "/drive/v1/files:batchUntrash");
    assert_eq!(requests[1].body, Some(json!({"ids": ["a"]})));
    assert_eq!(requests[2].segments, vec!["task-u".to_string()]);
    assert_eq!(requests[3].path, "/drive/v1/files:batchMove");
    assert_eq!(
        requests[3].body,
        Some(json!({"ids": ["a"], "to": {"parent_id": "t"}}))
    );
    assert_eq!(requests[4].segments, vec!["task-m".to_string()]);
}

#[tokio::test]
async fn restore_to_target_move_failure_is_unknown() {
    // PV-14: the second step failing or staying unclear reports Unknown for
    // the already-untrashed items, never Succeeded.
    let fake = Fake::ok(vec![
        resp(200, json!({"id": "t", "name": "T", "kind": "drive#folder"})),
        task_batch("task-u"),
        task("PHASE_TYPE_COMPLETE"),
        resp(500, json!({"error":"internal"})),
    ]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into())];
    let outcome = d
        .restore_entries(&scope(), &ids, Some(&EntryId("t".into())))
        .await
        .unwrap();
    match &outcome {
        RestoreOutcome::Restored(results) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown)
        }
        RestoreOutcome::OriginalParentMissing { .. } => panic!("target given"),
    }
    assert_eq!(fake.count(), 4);
}

#[tokio::test]
async fn restore_to_target_untrash_failure_sends_no_move() {
    // PV-14: only items confirmed untrashed may be moved.
    let fake = Fake::ok(vec![
        resp(200, json!({"id": "t", "name": "T", "kind": "drive#folder"})),
        resp(503, json!({"error":"unavailable"})),
    ]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into())];
    let outcome = d
        .restore_entries(&scope(), &ids, Some(&EntryId("t".into())))
        .await
        .unwrap();
    match &outcome {
        RestoreOutcome::Restored(results) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown)
        }
        RestoreOutcome::OriginalParentMissing { .. } => panic!("target given"),
    }
    assert_eq!(fake.count(), 2);
    assert!(
        fake.requests()
            .iter()
            .all(|r| r.path != "/drive/v1/files:batchMove")
    );
}

#[tokio::test]
async fn missing_target_sends_no_write() {
    let fake = Fake::ok(vec![resp(404, json!({"error": "file_not_found"}))]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into())];
    assert_eq!(
        d.restore_entries(&scope(), &ids, Some(&EntryId("gone".into())))
            .await,
        Err(DomainError::DriveNotFound)
    );
    assert_eq!(fake.count(), 1);
    assert!(fake.requests().iter().all(|r| r.method == "GET"));
}

#[tokio::test]
async fn restore_reads_each_parent_once() {
    // PV-14: items sharing a parent trigger exactly one parent lookup.
    let fake = Fake::ok(vec![
        resp(200, trashed_file("a", "p", "2026-02-01T00:00:00Z")),
        resp(200, trashed_file("b", "p", "2026-02-01T00:00:00Z")),
        resp(200, json!({"id": "p", "name": "P", "kind": "drive#folder"})),
        task_batch("task-u"),
        task("PHASE_TYPE_COMPLETE"),
    ]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into()), EntryId("b".into())];
    let outcome = d.restore_entries(&scope(), &ids, None).await.unwrap();
    match &outcome {
        RestoreOutcome::Restored(results) => {
            assert!(
                results
                    .iter()
                    .all(|item| item.outcome == MutationOutcome::Succeeded)
            );
        }
        RestoreOutcome::OriginalParentMissing { .. } => panic!("parent exists"),
    }
    let requests = fake.requests();
    let exact: Vec<(&str, Vec<String>)> = requests
        .iter()
        .map(|r| (r.path.as_str(), r.segments.clone()))
        .collect();
    assert_eq!(
        exact,
        vec![
            ("/drive/v1/files", vec!["a".to_string()]),
            ("/drive/v1/files", vec!["b".to_string()]),
            ("/drive/v1/files", vec!["p".to_string()]),
            ("/drive/v1/files:batchUntrash", vec![]),
            ("/drive/v1/tasks", vec!["task-u".to_string()]),
        ]
    );
}

#[tokio::test]
async fn restore_parent_in_trash_is_missing() {
    // PV-14: a parent that is itself trashed counts as missing.
    let fake = Fake::ok(vec![
        resp(200, trashed_file("a", "p", "2026-02-01T00:00:00Z")),
        resp(
            200,
            json!({"id": "p", "name": "P", "kind": "drive#folder",
                   "parent_id": "", "trashed": true}),
        ),
    ]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into())];
    let outcome = d.restore_entries(&scope(), &ids, None).await.unwrap();
    assert_eq!(
        outcome,
        RestoreOutcome::OriginalParentMissing {
            missing_ids: ids.to_vec(),
            original_path_label: "全部文件".into(),
        }
    );
    assert_eq!(fake.count(), 2);
    assert!(fake.requests().iter().all(|r| r.method == "GET"));
}

#[tokio::test]
async fn restore_to_target_any_move_error_is_unknown() {
    // PV2-11: after a successful untrash, every error of the batchMove step
    // (definite 4xx, auth, transport failure) yields Ok + Unknown items, and
    // exactly one batchMove per case — never a definite failure of the whole
    // restore, because the items already left the trash.
    for failure in ["400", "401", "403", "404", "429", "transport"] {
        let move_failure = match failure {
            "transport" => Err(TransportError),
            status => {
                let code: u16 = status.parse().unwrap();
                Ok(resp(
                    code,
                    json!({"error": match code {
                        401 => "unauthenticated",
                        404 => "file_not_found",
                        _ => "rejected",
                    }}),
                ))
            }
        };
        let fake = Fake::make(vec![
            Ok(resp(
                200,
                json!({"id": "t", "name": "T", "kind": "drive#folder"}),
            )),
            Ok(task_batch("task-u")),
            Ok(task("PHASE_TYPE_COMPLETE")),
            move_failure,
        ]);
        let (d, _delays) = drive(fake.clone());
        let outcome = d
            .restore_entries(&scope(), &[EntryId("a".into())], Some(&EntryId("t".into())))
            .await
            .unwrap_or_else(|error| panic!("{failure}: restore returned Err({error:?})"));
        match &outcome {
            RestoreOutcome::Restored(results) => {
                assert_eq!(
                    results[0].outcome,
                    MutationOutcome::Unknown,
                    "{failure}: expected Unknown"
                );
            }
            RestoreOutcome::OriginalParentMissing { .. } => {
                panic!("{failure}: target restore must not claim a missing parent")
            }
        }
        let moves = fake
            .requests()
            .iter()
            .filter(|r| r.path == "/drive/v1/files:batchMove")
            .count();
        assert_eq!(moves, 1, "{failure}: batchMove sent {moves} times");
        assert_eq!(fake.count(), 4, "{failure}: extra requests were sent");
    }
}

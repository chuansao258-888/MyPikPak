#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::{Fake, drive, query_value, resp};
use mypikpak_core::{drive::DriveRemote, trash::TrashRemote};
use mypikpak_domain::{
    drive::{
        DriveEntry, EntryCategory, EntryId, EntryKind, FolderCreateOutcome, MutationOutcome,
        RenameOutcome,
    },
    error::DomainError,
    session::AccountScope,
};
use mypikpak_provider_pikpak::TransportError;
use serde_json::json;

fn scope() -> AccountScope {
    "acct".into()
}

fn item_failed_ids(results: &[mypikpak_domain::drive::BatchItemResult]) -> Vec<String> {
    results
        .iter()
        .filter(|item| item.outcome == MutationOutcome::Failed)
        .map(|item| item.entry_id.0.clone())
        .collect()
}

#[tokio::test]
async fn create_folder_reads_nested_file_object() {
    let fake = Fake::ok(vec![resp(
        200,
        json!({"upload_type": "UPLOAD_TYPE_URL",
               "file": {"id":"new-folder","name":"新建","kind":"drive#folder",
                        "phase":"PHASE_TYPE_COMPLETE","parent_id":"p1","size":""}}),
    )]);
    let (d, delays) = drive(fake.clone());
    let outcome = d
        .create_folder(&scope(), Some(&EntryId("p1".into())), "新建")
        .await
        .unwrap();
    assert_eq!(
        outcome,
        FolderCreateOutcome::Created(DriveEntry {
            width: None,
            height: None,
            id: EntryId("new-folder".into()),
            name: "新建".into(),
            kind: EntryKind::Folder,
            category: EntryCategory::Folder,
            size_bytes: None,
            content_hash: None,
            modified_at: None,
            created_at: None,
            starred: false,
        })
    );
    let requests = fake.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/drive/v1/files");
    assert_eq!(requests[0].segments, Vec::<String>::new());
    assert_eq!(
        requests[0].body,
        Some(json!({"kind":"drive#folder","name":"新建","parent_id":"p1"}))
    );
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn create_folder_4xx_is_definite() {
    let fake = Fake::ok(vec![resp(
        400,
        json!({"error":"file_invalid_file_name","error_code":3,"error_description":""}),
    )]);
    let (d, delays) = drive(fake.clone());
    assert_eq!(
        d.create_folder(&scope(), None, "bad").await,
        Err(DomainError::InvalidInput)
    );
    assert_eq!(fake.count(), 1);
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn create_folder_duplicate_name_is_a_name_conflict() {
    let fake = Fake::ok(vec![resp(
        400,
        json!({"error":"file_duplicated_name","error_code":3,"error_description":""}),
    )]);
    let (d, delays) = drive(fake.clone());
    assert_eq!(
        d.create_folder(&scope(), None, "新建").await,
        Ok(FolderCreateOutcome::NameConflict {
            suggested_name: "新建(1)".into(),
        })
    );
    assert_eq!(fake.count(), 1);
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn rename_duplicate_name_is_a_name_conflict() {
    let fake = Fake::ok(vec![resp(
        400,
        json!({"error":"file_duplicated_name","error_code":3,"error_description":""}),
    )]);
    let (d, delays) = drive(fake.clone());
    assert_eq!(
        d.rename_entry(&scope(), &EntryId("f1".into()), "新名.mp4")
            .await,
        Ok(RenameOutcome::NameConflict {
            suggested_name: "新名(1).mp4".into(),
        })
    );
    assert_eq!(fake.count(), 1);
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn create_folder_5xx_is_ambiguous_and_not_retried() {
    let fake = Fake::ok(vec![resp(500, json!({"error":"internal"}))]);
    let (d, delays) = drive(fake.clone());
    assert_eq!(
        d.create_folder(&scope(), None, "n").await,
        Err(DomainError::MutationUnknown)
    );
    assert_eq!(fake.count(), 1, "a write must never be resent");
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn create_folder_transport_error_is_ambiguous() {
    let fake = Fake::make(vec![Err(TransportError)]);
    let (d, delays) = drive(fake.clone());
    assert_eq!(
        d.create_folder(&scope(), None, "n").await,
        Err(DomainError::MutationUnknown)
    );
    assert_eq!(fake.count(), 1);
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn rename_reads_top_level_file_object() {
    let fake = Fake::ok(vec![resp(
        200,
        json!({"id":"f1","name":"新名","kind":"drive#file","mime_type":"text/plain",
               "size":"7","modified_time":"2026-01-01T00:00:00Z"}),
    )]);
    let (d, _delays) = drive(fake.clone());
    let outcome = d
        .rename_entry(&scope(), &EntryId("f1".into()), "新名")
        .await
        .unwrap();
    assert_eq!(
        outcome,
        RenameOutcome::Renamed(DriveEntry {
            width: None,
            height: None,
            id: EntryId("f1".into()),
            name: "新名".into(),
            kind: EntryKind::File,
            category: EntryCategory::Doc,
            size_bytes: Some(7),
            content_hash: None,
            modified_at: Some("2026-01-01T00:00:00Z".into()),
            created_at: None,
            starred: false,
        })
    );
    let requests = fake.requests();
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].path, "/drive/v1/files");
    assert_eq!(requests[0].segments, vec!["f1".to_string()]);
    assert_eq!(requests[0].body, Some(json!({"name": "新名"})));
}

#[tokio::test]
async fn rename_not_found_maps() {
    let fake = Fake::ok(vec![resp(404, json!({"error":"file_not_found"}))]);
    let (d, delays) = drive(fake.clone());
    assert_eq!(
        d.rename_entry(&scope(), &EntryId("gone".into()), "n").await,
        Err(DomainError::DriveNotFound)
    );
    assert_eq!(fake.count(), 1);
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn star_and_unstar_use_the_colon_endpoints_and_ids_body() {
    let fake = Fake::ok(vec![resp(200, json!({})), resp(200, json!({}))]);
    let (d, _delays) = drive(fake.clone());
    let ids = [EntryId("a".into()), EntryId("b".into())];
    let starred = d.set_starred(&scope(), &ids, true).await.unwrap();
    assert!(
        starred
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    let unstarred = d.set_starred(&scope(), &ids, false).await.unwrap();
    assert!(
        unstarred
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    let requests = fake.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/drive/v1/files:star");
    assert_eq!(requests[1].path, "/drive/v1/files:unstar");
    for request in &requests {
        assert_eq!(request.body, Some(json!({"ids": ["a", "b"]})));
        assert!(request.query.is_empty());
    }
}

#[tokio::test]
async fn star_partial_failed_ids_are_reported() {
    let fake = Fake::ok(vec![resp(200, json!({"failed_ids": ["b"]}))]);
    let (d, _delays) = drive(fake.clone());
    let ids = [
        EntryId("a".into()),
        EntryId("b".into()),
        EntryId("c".into()),
    ];
    let results = d.set_starred(&scope(), &ids, true).await.unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(results[2].outcome, MutationOutcome::Succeeded);
    assert_eq!(results[1].outcome, MutationOutcome::Failed);
    assert_eq!(results[1].code.as_deref(), Some("failed_id"));
    assert_eq!(item_failed_ids(&results), vec!["b".to_string()]);
}

#[tokio::test]
async fn writes_never_send_twice() {
    for transport_failure in [false, true] {
        for op in 0..8u8 {
            let failure = || {
                if transport_failure {
                    Err(TransportError)
                } else {
                    Ok(resp(503, json!({"error":"slow_down"})))
                }
            };
            let fake = Fake::make(vec![failure()]);
            let (d, delays) = drive(fake.clone());
            let account = scope();
            let one = [EntryId("a".into())];
            let target = EntryId("t".into());
            let batch_unknown =
                |results: Result<Vec<mypikpak_domain::drive::BatchItemResult>, DomainError>| {
                    results.is_ok_and(|items| {
                        !items.is_empty()
                            && items
                                .iter()
                                .all(|item| item.outcome == MutationOutcome::Unknown)
                    })
                };
            match op {
                0 => assert_eq!(
                    d.create_folder(&account, None, "n").await,
                    Err(DomainError::MutationUnknown),
                    "op {op}"
                ),
                1 => assert_eq!(
                    d.rename_entry(&account, &one[0], "m").await,
                    Err(DomainError::MutationUnknown),
                    "op {op}"
                ),
                2 => assert!(batch_unknown(d.set_starred(&account, &one, true).await)),
                3 => assert!(batch_unknown(
                    d.move_entries(&account, &one, Some(&target)).await
                )),
                4 => assert!(batch_unknown(
                    d.copy_entries(&account, &one, Some(&target)).await
                )),
                5 => assert!(batch_unknown(d.move_to_trash(&account, &one).await)),
                6 => assert!(batch_unknown(d.delete_permanently(&account, &one).await)),
                _ => assert_eq!(
                    d.empty_trash(&account).await,
                    Err(DomainError::MutationUnknown),
                    "op {op}"
                ),
            }
            assert_eq!(fake.count(), 1, "op {op} resent its write");
            assert!(
                delays.lock().unwrap().is_empty(),
                "op {op} waited like a retry"
            );
        }
    }
}

#[tokio::test]
async fn unauthenticated_maps_to_auth_expired_for_reads_and_writes() {
    let fake = Fake::ok(vec![
        resp(
            401,
            json!({"error":"unauthenticated","error_code":16})
        );
        14
    ]);
    let (d, _delays) = drive(fake.clone());
    let account = scope();
    let one = [EntryId("a".into())];
    let target = EntryId("t".into());
    let expected = Err(DomainError::AuthExpired);
    assert_eq!(
        d.list_directory(&account, &Default::default()).await,
        expected
    );
    assert_eq!(
        d.get_entry(&account, &EntryId("a".into())).await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(
        d.create_folder(&account, None, "n").await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(
        d.rename_entry(&account, &one[0], "m").await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(
        d.set_starred(&account, &one, true).await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(
        d.move_entries(&account, &one, Some(&target)).await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(
        d.copy_entries(&account, &one, Some(&target)).await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(
        d.move_to_trash(&account, &one).await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(
        d.restore_entries(&account, &one, None).await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(
        d.delete_permanently(&account, &one).await.err(),
        Some(DomainError::AuthExpired)
    );
    assert_eq!(
        d.empty_trash(&account).await.err(),
        Some(DomainError::AuthExpired)
    );
    // Reads are not retried on 401 either: one request per operation.
    assert_eq!(fake.count(), 11);
    assert_eq!(query_value(&fake.requests()[0], "limit"), Some("100"));
}

#[tokio::test]
async fn ambiguous_write_status_table() {
    // PV-17: transport failure, 408 and any 5xx are ambiguous; 429 and the
    // remaining 4xx are definite. No status is ever retried.
    for status in [
        408u16, 500, 501, 502, 503, 504, 507, 509, 520, 521, 522, 523, 524,
    ] {
        let fake = Fake::ok(vec![resp(status, json!({"error":"gateway"}))]);
        let (d, delays) = drive(fake.clone());
        assert_eq!(
            d.create_folder(&scope(), None, "n").await,
            Err(DomainError::MutationUnknown),
            "status {status} must be ambiguous"
        );
        assert_eq!(fake.count(), 1, "status {status} was resent");
        assert!(delays.lock().unwrap().is_empty());
    }
    for status in [400u16, 403, 404, 409, 413, 429] {
        let fake = Fake::ok(vec![resp(status, json!({"error":"rejected"}))]);
        let (d, delays) = drive(fake.clone());
        let outcome = d.create_folder(&scope(), None, "n").await;
        assert_ne!(
            outcome,
            Err(DomainError::MutationUnknown),
            "status {status} must be definite"
        );
        assert!(outcome.is_err());
        assert_eq!(fake.count(), 1, "status {status} was resent");
        assert!(delays.lock().unwrap().is_empty());
    }
}

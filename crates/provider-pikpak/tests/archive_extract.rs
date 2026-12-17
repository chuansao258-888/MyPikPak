#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! `PikPakArchive` extraction (ARC-B5 `files:batchCopy`) and its status poll.

mod archive_common;
mod common;

use archive_common::*;
use common::{Fake, query_value, resp, timed};
use mypikpak_core::cloud::ports::ArchiveRemote;
use mypikpak_domain::{cloud::ArchiveExtractState, error::DomainError, transfers::OperationId};
use mypikpak_provider_pikpak::{ApiResponse, PikPakArchive};
use serde_json::{Value, json};

fn build(responses: Vec<ApiResponse>) -> (Fake, PikPakArchive<Fake>) {
    let fake = Fake::ok(responses);
    (fake.clone(), PikPakArchive::new(fake))
}

/// A receipted extraction: B1, one root page, one batchCopy.
fn chain_to_batch(task_id: &str) -> Vec<ApiResponse> {
    vec![
        meta(),
        page(vec![file("f1", "a.bin", "1", "")], ""),
        batch(task_id),
    ]
}

fn status_task(body: Value) -> ApiResponse {
    ApiResponse { status: 200, body }
}

#[tokio::test]
async fn extract_request_shape_with_header_and_password() {
    let (fake, archive) = build(chain_to_batch("copy-1"));
    let receipt =
        timed(archive.start_extract(&"acct".into(), extract_request("op-e", &["a.bin"], true)))
            .await
            .unwrap();
    // The batchCopy task id is the receipt (extract_id).
    assert_eq!(receipt.extract_id, "copy-1");
    assert_eq!(fake.count(), 3);
    // Selection ids come straight from the unchanged root, with no wildcard.
    assert_eq!(parent_id(&fake.requests()[1]), Some(ROOT_PARAM));
    assert!(
        fake.requests()
            .iter()
            .all(|request| parent_id(request) != Some("*"))
    );
    let sent = &fake.requests()[2];
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.path, "/drive/v1/files:batchCopy");
    assert!(sent.segments.is_empty());
    assert_eq!(query_value(sent, "unzip_password"), Some(PASSWORD));
    assert_eq!(sent.headers, token_header(TOKEN));
    assert_eq!(
        sent.body.clone().unwrap(),
        json!({ "ids": ["f1"], "to": { "parent_id": "folder-7" }, "with": [] })
    );
}

#[tokio::test]
async fn extract_missing_path_sends_no_write() {
    // PV4-04: both names resolve from ONE listing of the shared parent.
    let (fake, archive) = build(vec![meta(), page(vec![file("f1", "a.bin", "1", "")], "")]);
    let error = timed(archive.start_extract(
        &"acct".into(),
        extract_request("op-m", &["a.bin", "gone.bin"], false),
    ))
    .await
    .unwrap_err();
    assert_eq!(error, DomainError::InvalidInput);
    // Resolution stopped before the write: every request is a GET.
    assert_eq!(fake.count(), 2);
    assert!(
        fake.requests()
            .iter()
            .all(|request| request.method == "GET")
    );
}

#[tokio::test]
async fn extract_over_100_is_rejected_before_any_write() {
    // One receipt per batchCopy: PV-16 chunking is impossible, so oversized
    // selections are rejected unsent (reported gap to the design).
    let many: Vec<String> = (0..101).map(|index| format!("f{index}.bin")).collect();
    let (fake, archive) = build(vec![]);
    let request = mypikpak_core::cloud::ports::ExtractRequest {
        operation: OperationId("op-big".into()),
        archive_file_id: ARCHIVE_ID.into(),
        target_folder_id: Some("folder-7".into()),
        selected_paths: many,
        password: None,
    };
    let error = timed(archive.start_extract(&"acct".into(), request))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::InvalidInput);
    assert_eq!(fake.count(), 0);

    // "All" of a folder with 101 children hits the same bound after reading.
    let rows: Vec<Value> = (0..101)
        .map(|index| file(&format!("f{index}"), &format!("n{index}.bin"), "1", ""))
        .collect();
    let (fake, archive) = build(vec![meta(), page(rows, "")]);
    let error = timed(archive.start_extract(&"acct".into(), extract_request("op-all", &[], false)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::InvalidInput);
    assert!(
        fake.requests()
            .iter()
            .all(|request| request.method == "GET")
    );
}

#[tokio::test]
async fn extract_2xx_without_task_is_unknown() {
    let (fake, archive) = build(vec![
        meta(),
        page(vec![file("f1", "a.bin", "1", "")], ""),
        ApiResponse {
            status: 200,
            body: json!({}),
        },
    ]);
    let error =
        timed(archive.start_extract(&"acct".into(), extract_request("op-n", &["a.bin"], false)))
            .await
            .unwrap_err();
    // The copy may be running server-side: ambiguous, never a clean failure.
    assert_eq!(error, DomainError::OutcomeUnknown);
    assert_eq!(fake.count(), 3);
}

#[tokio::test]
async fn extract_5xx_is_ambiguous_and_sent_once() {
    let (fake, archive) = build(vec![
        meta(),
        page(vec![file("f1", "a.bin", "1", "")], ""),
        ApiResponse {
            status: 502,
            body: json!({"error": "bad_gateway"}),
        },
    ]);
    let error =
        timed(archive.start_extract(&"acct".into(), extract_request("op-5", &["a.bin"], false)))
            .await
            .unwrap_err();
    assert_eq!(error, DomainError::OutcomeUnknown);
    let posts = fake
        .requests()
        .iter()
        .filter(|request| request.method == "POST")
        .count();
    // PV-09/PV-17: the write went out exactly once and stays ambiguous.
    assert_eq!(posts, 1);
    assert_eq!(fake.count(), 3);
}

#[tokio::test]
async fn extract_status_mapping() {
    let rows: Vec<(Value, ArchiveExtractState, u32, u32)> = vec![
        (
            json!({"phase": "PHASE_TYPE_PENDING"}),
            ArchiveExtractState::Extracting,
            0,
            0,
        ),
        (
            json!({"phase": "PHASE_TYPE_RUNNING", "status_size": 7}),
            ArchiveExtractState::Extracting,
            0,
            7,
        ),
        (
            json!({"phase": "PHASE_TYPE_COMPLETE", "status_size": 3}),
            ArchiveExtractState::Completed,
            3,
            3,
        ),
        (
            // The server gives no counts: 0/total (reported gap).
            json!({"phase": "PHASE_TYPE_COMPLETE"}),
            ArchiveExtractState::Completed,
            0,
            0,
        ),
        (
            // PV4-06: no proven code distinguishes password vs corruption
            // and PV-03 forbids reading the server message — every ERROR
            // stays unknown (CLD-05 retry is the user path).
            json!({"phase": "PHASE_TYPE_ERROR", "message": "wrong unzip password"}),
            ArchiveExtractState::OutcomeUnknown,
            0,
            0,
        ),
        (
            json!({"phase": "PHASE_TYPE_ERROR", "message": "member is corrupted"}),
            ArchiveExtractState::OutcomeUnknown,
            0,
            0,
        ),
        (
            json!({"phase": "PHASE_TYPE_ERROR"}),
            ArchiveExtractState::OutcomeUnknown,
            0,
            0,
        ),
        (
            json!({"phase": "PHASE_TYPE_UNKNOW"}),
            ArchiveExtractState::OutcomeUnknown,
            0,
            0,
        ),
        (
            json!({"phase": "PHASE_TYPE_TELEPORTING"}),
            ArchiveExtractState::OutcomeUnknown,
            0,
            0,
        ),
    ];
    for (task_body, state, completed, total) in rows {
        let mut responses = chain_to_batch("copy-x");
        let mut body = task_body.clone();
        body["id"] = json!("copy-x");
        responses.push(status_task(body));
        let (_fake, archive) = build(responses);
        timed(archive.start_extract(
            &"acct".into(),
            extract_request(&format!("op-{state:?}"), &["a.bin"], false),
        ))
        .await
        .unwrap();
        let status = timed(
            archive.get_extract_status(&"acct".into(), &OperationId(format!("op-{state:?}"))),
        )
        .await
        .unwrap();
        assert_eq!(status.state, state, "row {task_body}");
        assert_eq!(status.completed_count, completed, "row {task_body}");
        assert_eq!(status.total_count, total, "row {task_body}");
    }
}

#[tokio::test]
async fn extract_status_unknown_operation() {
    let (fake, archive) = build(vec![]);
    // Unknown operation maps like the fake port: `TaskNotFound`, which core
    // settles as `OutcomeUnknown` (never a proven absence).
    let error = timed(archive.get_extract_status(&"acct".into(), &OperationId("never".into())))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::TaskNotFound);
    assert_eq!(fake.count(), 0);
}

#[tokio::test]
async fn virtual_root_extract_never_touches_decompress() {
    // An archive with a virtual root never touches `/decompress/v1/*`.
    let (fake, archive) = build(chain_to_batch("copy-d"));
    timed(archive.start_extract(&"acct".into(), extract_request("op-d", &["a.bin"], false)))
        .await
        .unwrap();
    assert!(
        fake.requests()
            .iter()
            .all(|request| !request.path.contains("/decompress"))
    );
}

#[tokio::test]
async fn extract_lists_each_parent_once() {
    // PV4-04: 100 selections across 2 folders resolve with one grouped
    // listing per parent, not one paging scan per selection.
    let a_rows: Vec<Value> = (0..60)
        .map(|index| file(&format!("fa{index}"), &format!("a{index}.bin"), "1", ""))
        .collect();
    let b_rows: Vec<Value> = (0..40)
        .map(|index| file(&format!("fb{index}"), &format!("b{index}.bin"), "1", ""))
        .collect();
    let mut paths: Vec<String> = (0..60).map(|index| format!("a/a{index}.bin")).collect();
    paths.extend((0..40).map(|index| format!("b/b{index}.bin")));
    let mut root_rows = vec![folder("id-a", "a"), folder("id-b", "b")];
    root_rows.extend(a_rows.clone());
    let (fake, archive) = build(vec![
        meta(),
        page(root_rows, ""),
        page(a_rows, ""),
        page(b_rows, ""),
        batch("copy-y"),
    ]);
    let request = mypikpak_core::cloud::ports::ExtractRequest {
        operation: OperationId("op-g".into()),
        archive_file_id: ARCHIVE_ID.into(),
        target_folder_id: Some("folder-7".into()),
        selected_paths: paths.clone(),
        password: None,
    };
    let receipt = timed(archive.start_extract(&"acct".into(), request))
        .await
        .unwrap();
    assert_eq!(receipt.extract_id, "copy-y");
    // B1, root walk, "a" names, "b" names, batchCopy.
    assert_eq!(fake.count(), 5);
    let posts = fake
        .requests()
        .iter()
        .filter(|request| request.method == "POST")
        .count();
    assert_eq!(posts, 1);
    let body = fake.requests()[4].body.clone().unwrap();
    let ids = body["ids"].as_array().unwrap();
    assert_eq!(ids.len(), 100);
    // Original selection order is preserved.
    assert_eq!(ids[0], json!("fa0"));
    assert_eq!(ids[59], json!("fa59"));
    assert_eq!(ids[60], json!("fb0"));
}

#[tokio::test]
async fn extract_with_expired_token_is_sent_once() {
    // PV4-10: an expired token on the WRITE is a definite 4xx rejection
    // (`InvalidInput`), never a password answer, and never replayed.
    let (fake, archive) = build(vec![
        meta(),
        page(vec![file("f1", "a.bin", "1", "")], ""),
        resp(400, json!({"error": "global_file_token_invalid"})),
    ]);
    let error =
        timed(archive.start_extract(&"acct".into(), extract_request("op-x", &["a.bin"], false)))
            .await
            .unwrap_err();
    assert_eq!(error, DomainError::InvalidInput);
    assert_eq!(fake.count(), 3);
    assert_eq!(
        fake.requests()
            .iter()
            .filter(|request| request.method == "POST")
            .count(),
        1
    );
}

#[tokio::test]
async fn retry_policy_archive_extract_token_renew() {
    // BE-R2 parity: TokenExpired on a pre-write read drops the chain and
    // retries exactly once (2 attempts, no sleep); a second expiry aborts the
    // whole extraction as invalid without sending the write.
    let (fake, archive) = build(vec![
        meta(),
        resp(400, json!({"error": "global_file_token_invalid"})),
        meta_with_token("gtok-renewed-2"),
        page(vec![file("f1", "a.bin", "1", "")], ""),
        batch("copy-renewed"),
    ]);
    let receipt =
        timed(archive.start_extract(&"acct".into(), extract_request("op-r", &["a.bin"], false)))
            .await
            .unwrap();
    assert_eq!(receipt.extract_id, "copy-renewed");
    assert_eq!(fake.count(), 5);
    assert_eq!(
        fake.requests()
            .iter()
            .filter(|request| request.method == "POST")
            .count(),
        1
    );

    let (fake, archive) = build(vec![
        meta(),
        resp(400, json!({"error": "global_file_token_invalid"})),
        meta_with_token("gtok-renewed-2"),
        resp(400, json!({"error": "global_file_token_invalid"})),
    ]);
    let error =
        timed(archive.start_extract(&"acct".into(), extract_request("op-r2", &["a.bin"], false)))
            .await
            .unwrap_err();
    assert_eq!(error, DomainError::DriveInvalidResponse);
    assert_eq!(fake.count(), 4);
    assert_eq!(
        fake.requests()
            .iter()
            .filter(|request| request.method == "POST")
            .count(),
        0,
        "the write is never sent"
    );
}

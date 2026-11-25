//! `PikPakCloud` reconciliation and record removal (CLD-03/CLD-06).

mod common;

use common::{Fake, query_value, resp, timed};
use mypikpak_core::cloud::ports::{CloudCreateRequest, CloudReceipt, CloudRemote, CloudTaskResult};
use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskKind},
    error::DomainError,
    transfers::OperationId,
};
use mypikpak_provider_pikpak::{ApiResponse, PikPakCloud};
use serde_json::json;

const LINK: &str = "https://mirror.example/a.bin?sig=topsecretlinkvalue";
const ACCOUNT: &str = "acct";

fn create_request(
    operation: &str,
    kind: CloudTaskKind,
    text: Option<&str>,
    folder: Option<&str>,
) -> CloudCreateRequest {
    CloudCreateRequest {
        operation: OperationId(operation.to_owned()),
        kind,
        text: text.map(str::to_owned),
        torrent_display: None,
        target_folder_id: folder.map(str::to_owned),
    }
}

fn created(task_id: &str) -> ApiResponse {
    resp(
        200,
        json!({
            "upload_type": "UPLOAD_TYPE_URL",
            "url": { "kind": "drive#url" },
            "task": { "id": task_id, "type": "offline", "phase": "PHASE_TYPE_PENDING", "progress": 0 }
        }),
    )
}

fn task_row(id: &str, phase: serde_json::Value) -> serde_json::Value {
    let mut row = json!({ "id": id, "type": "offline", "name": format!("{id}.bin") });
    if let Some(phase) = phase.as_str() {
        row["phase"] = json!(phase);
    }
    row
}

fn build(responses: Vec<ApiResponse>) -> (Fake, PikPakCloud<Fake>) {
    let fake = Fake::ok(responses);
    (fake.clone(), PikPakCloud::new(fake))
}

#[tokio::test]
async fn get_task_missing_maps() {
    // The core port's answer for a missing task is `TaskNotFound` (fake
    // reference), not the wire-generic `DriveNotFound`.
    let (fake, cloud) = build(vec![resp(404, json!({"error": "file_not_found"}))]);
    let error = timed(cloud.get_task(&ACCOUNT.into(), &CloudTaskId("gone".into())))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::TaskNotFound);
    let sent = &fake.requests()[0];
    assert_eq!(sent.method, "GET");
    assert_eq!(sent.path, "/drive/v1/tasks");
    assert_eq!(sent.segments, vec!["gone".to_string()]);
}

#[tokio::test]
async fn get_task_result_known_operation_confirmed() {
    let (fake, cloud) = build(vec![
        created("t-ok"),
        resp(200, task_row("t-ok", json!("PHASE_TYPE_RUNNING"))),
    ]);
    timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-c", CloudTaskKind::Url, Some(LINK), None),
    ))
    .await
    .unwrap();
    let result = timed(cloud.get_task_result(&ACCOUNT.into(), &OperationId("op-c".into())))
        .await
        .unwrap();
    assert_eq!(
        result,
        CloudTaskResult::Confirmed(CloudReceipt {
            task_id: CloudTaskId("t-ok".into())
        })
    );
    let read = &fake.requests()[1];
    assert_eq!(read.method, "GET");
    assert_eq!(read.path, "/drive/v1/tasks");
    assert_eq!(read.segments, vec!["t-ok".to_string()]);
}

#[tokio::test]
async fn get_task_result_failed_phase() {
    let (_fake, cloud) = build(vec![
        created("t-bad"),
        resp(
            200,
            json!({ "id": "t-bad", "phase": "PHASE_TYPE_ERROR", "message": "server text" }),
        ),
    ]);
    timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-f", CloudTaskKind::Url, Some(LINK), None),
    ))
    .await
    .unwrap();
    let result = timed(cloud.get_task_result(&ACCOUNT.into(), &OperationId("op-f".into())))
        .await
        .unwrap();
    assert_eq!(result, CloudTaskResult::Failed { retryable: true });
}

#[tokio::test]
async fn get_task_result_unknown_operation_is_unknown() {
    // No idempotency key server-side: never `Absent`, and nothing is sent.
    let (fake, cloud) = build(vec![]);
    let result = timed(cloud.get_task_result(&ACCOUNT.into(), &OperationId("never".into())))
        .await
        .unwrap();
    assert_eq!(result, CloudTaskResult::Unknown);
    assert_eq!(fake.count(), 0);
}

#[tokio::test]
async fn remove_never_deletes_files() {
    // CLD-06: the task record only; `delete_files` is fixed `false`.
    let (fake, cloud) = build(vec![resp(200, json!({}))]);
    timed(cloud.remove_task_record(&ACCOUNT.into(), &CloudTaskId("t-x".into())))
        .await
        .unwrap();
    assert_eq!(fake.count(), 1);
    let sent = &fake.requests()[0];
    assert_eq!(sent.method, "DELETE");
    assert_eq!(sent.path, "/drive/v1/tasks");
    assert_eq!(query_value(sent, "delete_files"), Some("false"));
    assert_eq!(query_value(sent, "task_ids"), Some("t-x"));
    assert_eq!(
        sent.query
            .iter()
            .filter(|(key, _)| key == "delete_files")
            .count(),
        1
    );
}

#[tokio::test]
async fn remove_5xx_is_ambiguous_and_sent_once() {
    // PV-17: 5xx on a write is `MutationUnknown`, sent exactly once.
    let (fake, cloud) = build(vec![resp(500, json!({"error": "internal"}))]);
    let error = timed(cloud.remove_task_record(&ACCOUNT.into(), &CloudTaskId("t-y".into())))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::MutationUnknown);
    assert_eq!(fake.count(), 1);
}

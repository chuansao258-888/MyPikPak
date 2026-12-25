#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod tcommon;

use std::sync::Arc;

use common::{Fake, resp, timed};
use mypikpak_core::transfers::ports::{UploadRemote, UploadRemoteRef, UploadResult};
use mypikpak_domain::{
    drive::EntryId,
    transfers::{OperationId, UploadReceipt},
};
use mypikpak_provider_pikpak::{ApiResponse, PikPakUpload};
use serde_json::{Value, json};
use tcommon::{ObjectFake, account, counter_handles, entry_body, harness};

async fn by_ref(responses: Vec<ApiResponse>, file_id: Option<&str>) -> UploadResult {
    let api = Fake::ok(responses);
    let (_delays, sleeper) = common::clocked();
    let (handles, _counter) = counter_handles();
    let up = PikPakUpload::with_sleeper(api.clone(), Arc::new(ObjectFake::new()), handles, sleeper);
    let reference = UploadRemoteRef {
        remote_file_id: file_id.map(str::to_owned),
        task_id: Some("task-1".to_owned()),
        receipt: None,
    };
    let outcome =
        timed(up.get_upload_result_by_ref(&account(), &OperationId("op-1".to_owned()), &reference))
            .await
            .expect("port read");
    assert_eq!(api.count(), usize::from(file_id.is_some()));
    outcome
}

/// TRF-U02 step 4: the drive file GET settles a persisted reference into
/// `Confirmed`, `Absent` or `Unknown`.
#[tokio::test]
async fn trf_u02_get_upload_result_by_ref_maps_complete_missing_pending() {
    assert_eq!(
        by_ref(
            vec![resp(200, entry_body("entry-1", "a.bin"))],
            Some("entry-1")
        )
        .await,
        UploadResult::Confirmed(UploadReceipt {
            remote_entry_id: EntryId("entry-1".to_owned()),
            final_name: "a.bin".to_owned(),
        })
    );
    assert_eq!(
        by_ref(
            vec![resp(404, json!({"error_code": "file_not_found"}))],
            Some("entry-1")
        )
        .await,
        UploadResult::Absent
    );
    assert_eq!(
        by_ref(
            vec![resp(
                200,
                json!({"id": "entry-1", "kind": "drive#file", "name": "a.bin",
                       "phase": "PHASE_TYPE_PENDING"})
            )],
            Some("entry-1")
        )
        .await,
        UploadResult::Unknown
    );
}

#[tokio::test]
async fn ref_read_without_id_or_on_transport_failure_stays_unknown() {
    // No reference: nothing is asked of the server.
    assert_eq!(by_ref(Vec::new(), None).await, UploadResult::Unknown);
    // A rejected read proves nothing either way.
    assert_eq!(
        by_ref(
            vec![resp(400, json!({"error_code": "bad_request"}))],
            Some("entry-1")
        )
        .await,
        UploadResult::Unknown
    );
    // A malformed body is unknown, never a false `Absent`.
    let broken: Value = json!({"kind": "drive#file"});
    assert_eq!(
        by_ref(vec![resp(200, broken)], Some("entry-1")).await,
        UploadResult::Unknown
    );
}

#[tokio::test]
async fn ref_read_of_a_trashed_entry_is_absent() {
    let body = json!({
        "id": "entry-1",
        "kind": "drive#file",
        "name": "a.bin",
        "size": "3",
        "phase": "PHASE_TYPE_COMPLETE",
        "trashed": true
    });
    assert_eq!(
        by_ref(vec![resp(200, body)], Some("entry-1")).await,
        UploadResult::Absent
    );
}

/// A receipt the session already produced settles without a request.
#[tokio::test]
async fn ref_read_with_a_receipt_confirms_without_a_request() {
    let api = Fake::ok(Vec::new());
    let (_delays, sleeper) = common::clocked();
    let (handles, _counter) = counter_handles();
    let up = PikPakUpload::with_sleeper(api.clone(), Arc::new(ObjectFake::new()), handles, sleeper);
    let reference = UploadRemoteRef {
        remote_file_id: Some("entry-1".to_owned()),
        task_id: None,
        receipt: Some(UploadReceipt {
            remote_entry_id: EntryId("entry-1".to_owned()),
            final_name: "a.bin".to_owned(),
        }),
    };
    assert!(matches!(
        timed(up.get_upload_result_by_ref(&account(), &OperationId("op-1".to_owned()), &reference))
            .await
            .unwrap(),
        UploadResult::Confirmed(_)
    ));
    assert_eq!(api.count(), 0);
}

#[tokio::test]
async fn a_fresh_adapter_reports_no_live_session_and_no_reference() {
    // TRF-U01: both reads describe the in-memory session only.
    let h = harness(vec![entry_body("entry-1", "a.bin")]);
    let operation = OperationId("op-1".to_owned());
    assert!(!h.up.has_live_session(&account(), &operation));
    assert_eq!(
        timed(h.up.upload_remote_ref(&account(), &operation))
            .await
            .unwrap(),
        None
    );
}

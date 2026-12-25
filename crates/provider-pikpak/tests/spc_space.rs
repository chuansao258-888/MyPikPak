#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! SPC-B01..B03 on the provider: the quota table, the reason a failed server
//! task keeps, and the stop at the first refusal. Every shape is synthetic.

mod archive_common;
mod common;

use archive_common::{batch, extract_request, file, meta, page};
use common::{Fake, drive, ids, resp, share_open_with, shared_file, task, task_batch, timed};
use mypikpak_core::cloud::ports::{ArchiveRemote, CloudListRequest, CloudListScope, CloudRemote};
use mypikpak_core::drive::DriveRemote;
use mypikpak_core::share::ShareRemote;
use mypikpak_domain::{
    cloud::{ArchiveExtractState, TarAction, TarPackRequest},
    drive::{EntryId, MutationOutcome},
    error::DomainError,
    session::AccountScope,
    transfers::OperationId,
};
use mypikpak_provider_pikpak::transport::classify::{self, ErrorPolicy};
use mypikpak_provider_pikpak::{PikPakArchive, PikPakCloud, TransportError};
use serde_json::{Value, json};

fn scope() -> AccountScope {
    "acct".into()
}

/// SPC-B01: every quota code against every status class, read and write.
#[test]
fn spc_b01_quota_codes_outrank_the_status_table() {
    let cases = [
        ("file_space_not_enough", DomainError::DriveSpaceFull),
        (
            "monthly_upload_size_exceeded",
            DomainError::TrafficQuotaReached,
        ),
        (
            "monthly_cloud_download_size_exceeded",
            DomainError::TrafficQuotaReached,
        ),
        (
            "monthly_download_size_exceeded",
            DomainError::TrafficQuotaReached,
        ),
        (
            "daily_download_size_exceeded",
            DomainError::TrafficQuotaReached,
        ),
        ("task_daily_create_limit", DomainError::DailyTaskLimit),
        (
            "task_daily_create_limit_offline",
            DomainError::DailyTaskLimit,
        ),
    ];
    for (code, expected) in cases {
        assert_eq!(classify::quota_refusal(code), Some(expected), "{code}");
        for status in [400u16, 403, 404, 408, 429, 500, 503, 599] {
            for field in ["error", "error_code", "code"] {
                let body = json!({ field: code });
                let signal = classify::signal_from_body(status, &body);
                for write in [false, true] {
                    assert_eq!(
                        classify::map_signal(&signal, write, ErrorPolicy::Api),
                        expected,
                        "{code} {status} {field} write={write}"
                    );
                }
            }
        }
    }
}

/// SPC-B01: the app's own limit is not a server code, and an unrelated code
/// keeps the status mapping.
#[test]
fn spc_b01_other_codes_keep_their_own_mapping() {
    assert_eq!(classify::quota_refusal("upload_limit_exceeded"), None);
    assert_eq!(classify::quota_refusal("invalid_argument"), None);
    assert_eq!(classify::quota_refusal(""), None);
    // A sentence that merely mentions a code is not the code.
    let prose = classify::signal_from_body(
        403,
        &json!({"error": "permission_denied", "message": "file_space_not_enough maybe"}),
    );
    assert_eq!(
        classify::map_signal(&prose, true, ErrorPolicy::Api),
        DomainError::PermissionDenied
    );
    let ambiguous = classify::signal_from_body(500, &json!({"error": "invalid_argument"}));
    assert_eq!(
        classify::map_signal(&ambiguous, true, ErrorPolicy::Api),
        DomainError::MutationUnknown
    );
}

/// SPC-F1/B01: quota codes come only from structured fields, never prose or `data`.
#[test]
fn spc_b01_quota_codes_come_only_from_structured_fields() {
    let ignored = [
        (
            403u16,
            json!({"error": "permission_denied", "message": "task_daily_create_limit is not valid here"}),
            false,
            DomainError::PermissionDenied,
        ),
        (
            403,
            json!({"error": "permission_denied", "error_description": "file_space_not_enough"}),
            false,
            DomainError::PermissionDenied,
        ),
        (
            500,
            json!({"error": "internal", "error_description": "file_space_not_enough"}),
            true,
            DomainError::MutationUnknown,
        ),
        (
            500,
            json!({"error": "internal", "data": {"detail": "file_space_not_enough"}}),
            true,
            DomainError::MutationUnknown,
        ),
        (
            403,
            json!({"error": "permission_denied", "data": {"reason": "file_space_not_enough"}}),
            false,
            DomainError::PermissionDenied,
        ),
        (
            403,
            json!({"error": "permission_denied", "details": [{"detail": "file_space_not_enough"}]}),
            false,
            DomainError::PermissionDenied,
        ),
    ];
    for (status, body, write, expected) in ignored {
        let signal = classify::signal_from_body(status, &body);
        assert_eq!(
            classify::map_signal(&signal, write, ErrorPolicy::Api),
            expected,
            "{status} {body}"
        );
    }
    let structured = [
        json!({"error": "internal", "details": [{"reason": "file_space_not_enough"}]}),
        json!({"error": "internal", "error_details": [{"code": "file_space_not_enough"}]}),
        json!({"error": "internal", "details": [{"error": "file_space_not_enough"}]}),
        json!({"code": "file_space_not_enough"}),
        json!({"error_code": "file_space_not_enough"}),
    ];
    for body in structured {
        let signal = classify::signal_from_body(500, &body);
        assert_eq!(
            classify::map_signal(&signal, true, ErrorPolicy::Api),
            DomainError::DriveSpaceFull,
            "{body}"
        );
    }
}

/// SPC-F1/B01: the daily task limit prefix only matches an identifier.
#[test]
fn spc_b01_daily_task_limit_prefix_needs_an_identifier() {
    for code in [
        "task_daily_create_limit",
        "task_daily_create_limit_offline",
        "task_daily_create_limit_x_2",
    ] {
        assert_eq!(
            classify::quota_refusal(code),
            Some(DomainError::DailyTaskLimit),
            "{code}"
        );
    }
    for code in [
        "task_daily_create_limit is not valid here",
        "task_daily_create_limit_",
        "task_daily_create_limit-offline",
        "task_daily_create_limitX",
    ] {
        assert_eq!(classify::quota_refusal(code), None, "{code}");
    }
}

/// SPC-B01: a refusal is not repeated by itself, even on a retryable status.
#[tokio::test]
async fn spc_b01_a_quota_refusal_is_not_retried() {
    let fake = Fake::ok(vec![resp(429, json!({"error": "task_daily_create_limit"}))]);
    let cloud = PikPakCloud::new(fake.clone());
    let error = timed(cloud.list_tasks(
        &scope(),
        CloudListRequest {
            scope: CloudListScope::Active,
            cursor: None,
        },
    ))
    .await
    .unwrap_err();
    assert_eq!(error, DomainError::DailyTaskLimit);
    assert_eq!(fake.count(), 1, "one attempt only, no back-off");
}

fn failed_task(reason: Value) -> Value {
    json!({
        "id": "task-1",
        "type": "offline",
        "phase": "PHASE_TYPE_ERROR",
        "progress": 0,
        "message": "synthetic sentence that names nothing",
        "error": reason,
    })
}

/// SPC-B02: a cloud-download task keeps the refusal its code field names.
#[tokio::test]
async fn spc_b02_cloud_download_task_keeps_the_reason() {
    for (code, expected) in [
        ("file_space_not_enough", "drive_space_full"),
        (
            "monthly_cloud_download_size_exceeded",
            "traffic_quota_reached",
        ),
        ("task_daily_create_limit", "daily_task_limit"),
    ] {
        let fake = Fake::ok(vec![resp(
            200,
            json!({"tasks": [failed_task(json!(code))], "next_page_token": ""}),
        )]);
        let cloud = PikPakCloud::new(fake.clone());
        let page = timed(cloud.list_tasks(
            &scope(),
            CloudListRequest {
                scope: CloudListScope::Active,
                cursor: None,
            },
        ))
        .await
        .unwrap();
        assert_eq!(
            page.tasks[0].error_code.as_deref(),
            Some(expected),
            "{code}"
        );
    }
}

/// SPC-F12/B02: details reason and a nested error object keep the refusal.
#[tokio::test]
async fn spc_b02_task_reason_from_details_and_nested_error() {
    let shapes = [
        json!({
            "id": "task-1", "phase": "PHASE_TYPE_ERROR",
            "details": [{"@type": "type.googleapis.com/google.rpc.ErrorInfo", "reason": "file_space_not_enough"}],
        }),
        json!({
            "id": "task-1", "phase": "PHASE_TYPE_ERROR",
            "error": {"code": "file_space_not_enough"},
        }),
        json!({
            "id": "task-1", "phase": "PHASE_TYPE_ERROR",
            "error_details": [{"reason": "file_space_not_enough"}],
        }),
    ];
    for task in shapes {
        let fake = Fake::ok(vec![resp(
            200,
            json!({"tasks": [task], "next_page_token": ""}),
        )]);
        let cloud = PikPakCloud::new(fake);
        let page = timed(cloud.list_tasks(
            &scope(),
            CloudListRequest {
                scope: CloudListScope::Active,
                cursor: None,
            },
        ))
        .await
        .unwrap();
        assert_eq!(
            page.tasks[0].error_code.as_deref(),
            Some("drive_space_full")
        );
    }
    // A numeric error_code is an unrecognized shape, never a quota refusal.
    let _ = mypikpak_provider_pikpak::diag::drain();
    let fake = Fake::ok(vec![resp(
        200,
        json!({"tasks": [{"id": "task-1", "phase": "PHASE_TYPE_ERROR", "error_code": 8}], "next_page_token": ""}),
    )]);
    let cloud = PikPakCloud::new(fake);
    let page = timed(cloud.list_tasks(
        &scope(),
        CloudListRequest {
            scope: CloudListScope::Active,
            cursor: None,
        },
    ))
    .await
    .unwrap();
    assert_eq!(page.tasks[0].error_code.as_deref(), Some("task_error"));
    let lines = mypikpak_provider_pikpak::diag::drain();
    assert!(
        lines
            .iter()
            .any(|line| line.contains("reason=unrecognized fields=0 kinds=num")),
        "the unrecognized reason shape is logged: {lines:?}"
    );
}

/// SPC-B02: without a code field the reason stays the generic task error; a
/// sentence that contains the code is never read.
#[tokio::test]
async fn spc_b02_cloud_download_task_without_a_code_field_stays_generic() {
    let fake = Fake::ok(vec![resp(
        200,
        json!({"tasks": [json!({
            "id": "task-1",
            "phase": "PHASE_TYPE_ERROR",
            "message": "file_space_not_enough",
        })], "next_page_token": ""}),
    )]);
    let cloud = PikPakCloud::new(fake);
    let page = timed(cloud.list_tasks(
        &scope(),
        CloudListRequest {
            scope: CloudListScope::Active,
            cursor: None,
        },
    ))
    .await
    .unwrap();
    assert_eq!(page.tasks[0].error_code.as_deref(), Some("task_error"));
}

/// SPC-B02: copy keeps the reason for every id of the refused portion.
#[tokio::test]
async fn spc_b02_copy_task_keeps_the_reason() {
    let fake = Fake::ok(vec![
        task_batch("task-9"),
        resp(200, failed_task(json!("file_space_not_enough"))),
    ]);
    let (d, _delays) = drive(fake.clone());
    let results = timed(d.copy_entries(
        &scope(),
        &[EntryId("a".into()), EntryId("b".into())],
        Some(&EntryId("t".into())),
    ))
    .await
    .unwrap();
    assert!(results.iter().all(|item| {
        item.outcome == MutationOutcome::Failed && item.code.as_deref() == Some("drive_space_full")
    }));
}

#[tokio::test]
async fn spc_b02_trash_task_keeps_the_reason() {
    use mypikpak_core::trash::TrashRemote;
    let fake = Fake::ok(vec![
        task_batch("task-9"),
        resp(200, failed_task(json!("file_space_not_enough"))),
    ]);
    let (d, _delays) = drive(fake.clone());
    let error = timed(d.empty_trash(&scope())).await.unwrap_err();
    assert_eq!(error, DomainError::DriveSpaceFull);
}

/// SPC-B02: saving a share keeps the reason for the whole portion.
#[tokio::test]
async fn spc_b02_share_save_keeps_the_reason() {
    let fake = Fake::ok(vec![
        share_open_with(
            "OK",
            vec![shared_file("f1", "一.mkv", "drive#file", "10")],
            "",
            Some("PT-9"),
        ),
        resp(200, json!({"restore_task_id": "T1"})),
        resp(200, failed_task(json!("file_space_not_enough"))),
    ]);
    let (d, _delays) = drive(fake.clone());
    let results = timed(d.save(
        &scope(),
        "SHAREID1234SHAREID1234",
        None,
        &["f1".to_owned()],
        Some(&EntryId("dst".into())),
    ))
    .await
    .unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Failed);
    assert_eq!(results[0].code.as_deref(), Some("drive_space_full"));
}

/// SPC-B02: the ARC-03 unzip task keeps the reason.
#[tokio::test]
async fn spc_b02_unzip_decompress_task_keeps_the_reason() {
    let fake = Fake::ok(vec![
        resp(
            200,
            json!({
                "id": "zip-1", "kind": "drive#file", "name": "synthetic.zip",
                "hash": "OTHERHASH", "params": { "gcid": "SYNTHETICGCID" },
            }),
        ),
        resp(
            200,
            json!({ "status": "OK", "current_path": "", "title": "synthetic.zip",
                    "files": [json!({ "index": 0, "filename": "a.txt", "filesize": "1",
                                      "kind": "drive#file", "path": "a.txt" })] }),
        ),
        resp(200, json!({ "status": "OK", "task_id": "unzip-1" })),
        resp(
            200,
            json!({ "phase": "PHASE_TYPE_ERROR", "error": "file_space_not_enough" }),
        ),
    ]);
    let archive = PikPakArchive::new(fake.clone());
    let mut request = extract_request("op-spc", &["a.txt"], true);
    request.target_folder_id = None;
    timed(archive.start_extract(&scope(), request))
        .await
        .unwrap();
    let status = timed(archive.get_extract_status(&scope(), &OperationId("op-spc".into())))
        .await
        .unwrap();
    assert_eq!(status.state, ArchiveExtractState::Failed);
    assert_eq!(status.error_code.as_deref(), Some("drive_space_full"));
}

/// SPC-B02: the batchCopy unzip route keeps the reason too; any other ERROR
/// stays unknown (PV4-06).
#[tokio::test]
async fn spc_b02_unzip_chain_task_keeps_the_reason() {
    for (reason, expected_state, expected_code) in [
        (
            json!("file_space_not_enough"),
            ArchiveExtractState::Failed,
            Some("drive_space_full"),
        ),
        (
            json!("something_else"),
            ArchiveExtractState::OutcomeUnknown,
            None,
        ),
    ] {
        let fake = Fake::ok(vec![
            meta(),
            page(vec![file("f1", "a.bin", "1", "")], ""),
            batch("copy-1"),
            resp(200, failed_task(reason.clone())),
        ]);
        let archive = PikPakArchive::new(fake.clone());
        timed(archive.start_extract(&scope(), extract_request("op-chain", &["a.bin"], true)))
            .await
            .unwrap();
        let status = timed(archive.get_extract_status(&scope(), &OperationId("op-chain".into())))
            .await
            .unwrap();
        assert_eq!(status.state, expected_state, "{reason}");
        assert_eq!(status.error_code.as_deref(), expected_code, "{reason}");
    }
}

/// SPC-F2/B01: a 2xx write with a quota error object is a refusal; a task
/// object carrying `phase` is not.
#[tokio::test]
async fn spc_b02_write_2xx_quota_error_is_a_refusal() {
    for body in [
        json!({"error": "file_space_not_enough"}),
        json!({"error_code": "file_space_not_enough"}),
        json!({"error_details": [{"reason": "file_space_not_enough"}]}),
    ] {
        let fake = Fake::ok(vec![resp(200, body)]);
        let cloud = PikPakCloud::new(fake);
        let request = TarPackRequest {
            action: TarAction::Pack,
            entry_ids: vec!["folder-1".to_owned()],
            origin_folder_id: None,
            file_name: String::new(),
        };
        let receipt =
            timed(cloud.create_tar_pack(&scope(), &request, &OperationId("op-tar".into())))
                .await
                .unwrap();
        let stop = receipt.stopped.expect("the run stopped");
        assert_eq!(stop.error, DomainError::DriveSpaceFull);
    }
    let fake = Fake::ok(vec![resp(
        200,
        json!({"phase": "PHASE_TYPE_ERROR", "error": "file_space_not_enough"}),
    )]);
    let cloud = PikPakCloud::new(fake);
    let request = TarPackRequest {
        action: TarAction::Pack,
        entry_ids: vec!["folder-1".to_owned()],
        origin_folder_id: None,
        file_name: String::new(),
    };
    let receipt = timed(cloud.create_tar_pack(&scope(), &request, &OperationId("op-tar".into())))
        .await
        .unwrap();
    assert!(
        receipt.stopped.is_none(),
        "a task object is not a refusal here"
    );
}

/// SPC-F2: the decompress `status` field refuses a quota code too.
#[tokio::test]
async fn spc_b02_decompress_submit_status_refusal() {
    let fake = Fake::ok(vec![
        resp(
            200,
            json!({
                "id": "zip-1", "kind": "drive#file", "name": "synthetic.zip",
                "hash": "OTHERHASH", "params": { "gcid": "SYNTHETICGCID" },
            }),
        ),
        resp(
            200,
            json!({ "status": "OK", "current_path": "", "title": "synthetic.zip",
                    "files": [json!({ "index": 0, "filename": "a.txt", "filesize": "1",
                                      "kind": "drive#file", "path": "a.txt" })] }),
        ),
        resp(200, json!({ "status": "file_space_not_enough" })),
    ]);
    let archive = PikPakArchive::new(fake);
    let mut request = extract_request("op-spc", &["a.txt"], true);
    request.target_folder_id = None;
    let error = timed(archive.start_extract(&scope(), request))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::DriveSpaceFull);
}

/// SPC-B02: pack and unpack keep the refusal of the entry that stopped the run.
#[tokio::test]
async fn spc_b02_tar_pack_and_unpack_keep_the_reason() {
    for action in [TarAction::Pack, TarAction::Unpack] {
        let fake = Fake::ok(vec![resp(
            403,
            json!({"error": "file_space_not_enough", "error_description": "synthetic"}),
        )]);
        let cloud = PikPakCloud::new(fake.clone());
        let request = TarPackRequest {
            action,
            entry_ids: vec!["folder-1".to_owned(), "folder-2".to_owned()],
            origin_folder_id: None,
            file_name: String::new(),
        };
        let receipt =
            timed(cloud.create_tar_pack(&scope(), &request, &OperationId("op-tar".into())))
                .await
                .unwrap();
        let stop = receipt.stopped.expect("the run stopped");
        assert_eq!(stop.error, DomainError::DriveSpaceFull);
        assert_eq!(stop.converted, 0);
        // SPC-B03: the second entry was never sent.
        assert_eq!(fake.count(), 1);
    }
}

/// SPC-B03: a refused portion stops the batch; the rest is reported not sent.
#[tokio::test]
async fn spc_b03_copy_stops_at_the_first_refused_portion() {
    let count = mypikpak_provider_pikpak::WRITE_BATCH_IDS_MAX + 5;
    let fake = Fake::ok(vec![resp(400, json!({"error": "file_space_not_enough"}))]);
    let (d, _delays) = drive(fake.clone());
    let entries = ids(count as u32, "e");
    let error = timed(d.copy_entries(&scope(), &entries, Some(&EntryId("t".into()))))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::DriveSpaceFull);
    assert_eq!(fake.count(), 1, "the second portion is not sent");
}

/// SPC-B03: a refusal in a later portion keeps the earlier successes and marks
/// the refused portion and the unsent remainder.
#[tokio::test]
async fn spc_b03_a_later_refusal_keeps_earlier_successes() {
    let batch = mypikpak_provider_pikpak::WRITE_BATCH_IDS_MAX;
    let count = batch * 2 + 5;
    let responses = vec![
        task_batch("task-ok"),
        task("PHASE_TYPE_COMPLETE"),
        resp(400, json!({"error": "file_space_not_enough"})),
    ];
    let fake = Fake::ok(responses);
    let (d, _delays) = drive(fake.clone());
    let entries = ids(count as u32, "e");
    let results = timed(d.copy_entries(&scope(), &entries, Some(&EntryId("t".into()))))
        .await
        .unwrap();
    assert_eq!(results.len(), count);
    assert!(
        results[..batch]
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    assert!(
        results[batch..batch * 2]
            .iter()
            .all(|item| item.outcome == MutationOutcome::Failed
                && item.code.as_deref() == Some("drive_space_full")),
        "every entry of the refused portion carries the reason"
    );
    assert!(
        results[batch * 2..]
            .iter()
            .all(|item| item.outcome == MutationOutcome::Failed
                && item.code.as_deref() == Some("not_sent")),
        "every entry of the unsent remainder carries not_sent"
    );
    assert_eq!(fake.count(), 3, "no portion after the refusal");
}

/// SPC-F3/PV-16: an ambiguous later portion stays unknown with its receipt and
/// the remaining portion is not sent.
#[tokio::test]
async fn spc_b03_share_save_later_ambiguous_portion_stays_unknown() {
    let batch = mypikpak_provider_pikpak::WRITE_BATCH_IDS_MAX;
    let count = batch * 2 + 5;
    let files: Vec<_> = (0..count)
        .map(|index| {
            shared_file(
                &format!("f{index}"),
                &format!("name{index}"),
                "drive#file",
                "10",
            )
        })
        .collect();
    let fake = Fake::make(vec![
        Ok(share_open_with("OK", files, "", Some("PT-9"))),
        Ok(resp(200, json!({"restore_task_id": "T1"}))),
        Ok(resp(
            200,
            json!({"id": "T1", "phase": "PHASE_TYPE_COMPLETE"}),
        )),
        Err(TransportError),
    ]);
    let (d, _delays) = drive(fake.clone());
    let ids: Vec<String> = (0..count).map(|index| format!("f{index}")).collect();
    let results = timed(d.save(
        &scope(),
        "SHAREID1234SHAREID1234",
        None,
        &ids,
        Some(&EntryId("dst".into())),
    ))
    .await
    .unwrap();
    assert_eq!(results.len(), count);
    assert!(
        results[..batch]
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    assert!(results[batch..batch * 2].iter().all(|item| {
        item.outcome == MutationOutcome::Unknown && item.code.as_deref() == Some("ambiguous")
    }));
    assert!(results[batch * 2..].iter().all(|item| {
        item.outcome == MutationOutcome::Failed && item.code.as_deref() == Some("not_sent")
    }));
    let restores = fake
        .requests()
        .iter()
        .filter(|request| request.path == "/drive/v1/share/restore")
        .count();
    assert_eq!(restores, 2, "the third portion is never sent");
}

/// SPC-B02/B03: a restore task that ends with a quota refusal marks its whole
/// portion failed with that code and later portions are never sent.
#[tokio::test]
async fn spc_b03_share_save_portion_stops_at_a_quota_refusal() {
    let count = mypikpak_provider_pikpak::WRITE_BATCH_IDS_MAX * 2 + 5;
    let files: Vec<_> = (0..count)
        .map(|index| {
            shared_file(
                &format!("f{index}"),
                &format!("name{index}"),
                "drive#file",
                "10",
            )
        })
        .collect();
    let fake = Fake::ok(vec![
        share_open_with("OK", files, "", Some("PT-9")),
        resp(200, json!({"restore_task_id": "T1"})),
        resp(200, json!({"id": "T1", "phase": "PHASE_TYPE_COMPLETE"})),
        resp(200, json!({"restore_task_id": "T2"})),
        resp(
            200,
            json!({"id": "T2", "phase": "PHASE_TYPE_ERROR", "error": "file_space_not_enough"}),
        ),
    ]);
    let (d, _delays) = drive(fake.clone());
    let ids: Vec<String> = (0..count).map(|index| format!("f{index}")).collect();
    let results = timed(d.save(
        &scope(),
        "SHAREID1234SHAREID1234",
        None,
        &ids,
        Some(&EntryId("dst".into())),
    ))
    .await
    .unwrap();
    let batch = mypikpak_provider_pikpak::WRITE_BATCH_IDS_MAX;
    assert_eq!(results.len(), count);
    assert_eq!(
        results[..batch]
            .iter()
            .filter(|item| item.outcome == MutationOutcome::Succeeded)
            .count(),
        batch
    );
    assert!(
        results[batch..batch * 2]
            .iter()
            .all(|item| item.outcome == MutationOutcome::Failed
                && item.code.as_deref() == Some("drive_space_full"))
    );
    assert!(
        results[batch * 2..]
            .iter()
            .all(|item| item.outcome == MutationOutcome::Failed
                && item.code.as_deref() == Some("not_sent"))
    );
    let restores = fake
        .requests()
        .iter()
        .filter(|request| request.path == "/drive/v1/share/restore")
        .count();
    assert_eq!(restores, 2, "the third portion is never sent");
}

/// SPC-B03: a task-based quota refusal in a copy chunk stops the later
/// portions instead of sending them to the same refusal.
#[tokio::test]
async fn spc_b03_copy_task_refusal_stops_later_portions() {
    let count = mypikpak_provider_pikpak::WRITE_BATCH_IDS_MAX + 5;
    let fake = Fake::ok(vec![
        task_batch("task-1"),
        resp(200, failed_task(json!("file_space_not_enough"))),
    ]);
    let (d, _delays) = drive(fake.clone());
    let entries = ids(count as u32, "e");
    let results = timed(d.copy_entries(&scope(), &entries, Some(&EntryId("t".into()))))
        .await
        .unwrap();
    let batch = mypikpak_provider_pikpak::WRITE_BATCH_IDS_MAX;
    assert_eq!(results.len(), count);
    assert!(
        results[..batch]
            .iter()
            .all(|item| item.outcome == MutationOutcome::Failed
                && item.code.as_deref() == Some("drive_space_full"))
    );
    assert!(
        results[batch..]
            .iter()
            .all(|item| item.outcome == MutationOutcome::Failed
                && item.code.as_deref() == Some("not_sent"))
    );
    assert_eq!(fake.count(), 2, "no request for the second portion");
}

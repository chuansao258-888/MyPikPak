#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! `PikPakCloud` (CLD-01..06) against a scripted transport.

mod common;

use common::{Fake, query_value, resp, timed};
use mypikpak_core::cloud::ports::{
    CloudCreateRequest, CloudListRequest, CloudListScope, CloudRemote, ResourceStatus,
};
use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskKind, CloudTaskState},
    error::DomainError,
    transfers::OperationId,
};
use mypikpak_provider_pikpak::PikPakCloud;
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

fn created(task_id: &str) -> mypikpak_provider_pikpak::ApiResponse {
    resp(
        200,
        json!({
            "upload_type": "UPLOAD_TYPE_URL",
            "url": { "kind": "drive#url" },
            "task": { "id": task_id, "type": "offline", "phase": "PHASE_TYPE_PENDING", "progress": 0 }
        }),
    )
}

async fn cloud_ok(
    responses: Vec<mypikpak_provider_pikpak::ApiResponse>,
) -> (Fake, PikPakCloud<Fake>) {
    let fake = Fake::ok(responses);
    let cloud = PikPakCloud::new(fake.clone());
    (fake, cloud)
}

#[tokio::test]
async fn create_url_request_shape() {
    let (fake, cloud) = cloud_ok(vec![created("t-9")]).await;
    let receipt = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-u", CloudTaskKind::Url, Some(LINK), Some("folder-1")),
    ))
    .await
    .unwrap();
    assert_eq!(receipt.task_id, CloudTaskId("t-9".into()));
    assert_eq!(fake.count(), 1);
    let sent = &fake.requests()[0];
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.path, "/drive/v1/files");
    assert!(sent.segments.is_empty() && sent.query.is_empty() && sent.headers.is_empty());
    assert_eq!(
        sent.body.clone().unwrap(),
        json!({
            "kind": "drive#file",
            "upload_type": "UPLOAD_TYPE_URL",
            "url": { "url": LINK },
            "params": { "with_thumbnail": "true", "from": "manual" },
            "parent_id": "folder-1",
        })
    );
}

#[tokio::test]
async fn clip3b_create_parses_preview_metadata() {
    // CLD-01 answers a `with_thumbnail` create with the preview the modal card
    // shows: `file_name`, `file_size` (string or number) and the signed
    // `params.thumbnail_link`.
    let (fake, cloud) = cloud_ok(vec![resp(
        200,
        json!({
            "task": {
                "id": "t-p",
                "type": "offline",
                "phase": "PHASE_TYPE_PENDING",
                "file_name": "海边纪录片.mkv",
                "file_size": "1073741824",
                "params": { "thumbnail_link": "https://cdn.example/thumb/a.jpg?sig=secret" }
            }
        }),
    )])
    .await;
    let magnet = "magnet:?xt=urn:btih:abc";
    let receipt = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-p", CloudTaskKind::Magnet, Some(magnet), None),
    ))
    .await
    .unwrap();
    assert_eq!(receipt.task_id, CloudTaskId("t-p".into()));
    assert_eq!(receipt.preview.file_name.as_deref(), Some("海边纪录片.mkv"));
    assert_eq!(receipt.preview.file_size, Some(1_073_741_824));
    assert_eq!(
        receipt
            .preview
            .thumbnail_url
            .as_ref()
            .map(|link| link.expose()),
        Some("https://cdn.example/thumb/a.jpg?sig=secret")
    );
    // PV-12: the signed link never renders, and neither does the raw magnet.
    let shown = format!("{receipt:?}");
    assert!(
        !shown.contains("secret"),
        "thumbnail link leaked into Debug"
    );
    assert!(!shown.contains("magnet:?"), "grant leaked into Debug");
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn clip3b_create_accepts_numeric_size_and_absent_preview() {
    // A numeric `file_size` reads the same, and a reply without preview fields
    // still admits the task with every member absent.
    let (numeric, cloud) = cloud_ok(vec![resp(
        200,
        json!({ "task": { "id": "t-n", "file_size": 2048, "name": "n.bin" } }),
    )])
    .await;
    let receipt = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-n", CloudTaskKind::Url, Some(LINK), None),
    ))
    .await
    .unwrap();
    assert_eq!(receipt.preview.file_size, Some(2048));
    assert_eq!(receipt.preview.file_name.as_deref(), Some("n.bin"));
    assert!(receipt.preview.thumbnail_url.is_none());
    assert_eq!(numeric.count(), 1);

    let (_, cloud) = cloud_ok(vec![created("t-bare")]).await;
    let bare = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-b", CloudTaskKind::Url, Some(LINK), None),
    ))
    .await
    .unwrap();
    assert_eq!(bare.task_id, CloudTaskId("t-bare".into()));
    assert!(bare.preview.file_name.is_none());
    assert!(bare.preview.file_size.is_none());
    assert!(bare.preview.thumbnail_url.is_none());
}

#[tokio::test]
async fn clip3b_ignores_a_non_http_thumbnail_link() {
    // A malformed or non-http link is a bug or an attack, never a proxied URL.
    let (_, cloud) = cloud_ok(vec![resp(
        200,
        json!({
            "task": {
                "id": "t-x",
                "params": { "thumbnail_link": "javascript:alert(1)" }
            }
        }),
    )])
    .await;
    let receipt = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-x", CloudTaskKind::Url, Some(LINK), None),
    ))
    .await
    .unwrap();
    assert!(receipt.preview.thumbnail_url.is_none());
}

#[tokio::test]
async fn create_magnet_request_shape() {
    let magnet = "magnet:?xt=urn:btih:deadbeefdeadbeefdeadbeefdeadbeefdeadbeef";
    let (fake, cloud) = cloud_ok(vec![created("t-m")]).await;
    let receipt = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request(
            "op-m",
            CloudTaskKind::Magnet,
            Some(magnet),
            Some("folder-1"),
        ),
    ))
    .await
    .unwrap();
    assert_eq!(receipt.task_id, CloudTaskId("t-m".into()));
    let sent = &fake.requests()[0];
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.path, "/drive/v1/files");
    assert_eq!(
        sent.body.clone().unwrap(),
        json!({
            "kind": "drive#file",
            "upload_type": "UPLOAD_TYPE_URL",
            "url": { "url": magnet },
            "params": { "with_thumbnail": "true", "from": "manual" },
            "parent_id": "folder-1",
        })
    );
}

#[tokio::test]
async fn create_bare_cid_normalizes_to_magnet_and_includes_params() {
    let cid = "DeAdBeEf0123456789AbCdEf0123456789aBcDeF";
    let (fake, cloud) = cloud_ok(vec![created("t-cid")]).await;
    let receipt = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request(
            "op-cid",
            CloudTaskKind::Magnet,
            Some(&format!("  {cid}  ")),
            None,
        ),
    ))
    .await
    .unwrap();
    assert_eq!(receipt.task_id, CloudTaskId("t-cid".into()));
    let sent = &fake.requests()[0];
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.path, "/drive/v1/files");
    assert_eq!(
        sent.body.clone().unwrap(),
        json!({
            "kind": "drive#file",
            "upload_type": "UPLOAD_TYPE_URL",
            "url": { "url": format!("magnet:?xt=urn:btih:{cid}") },
            "params": { "with_thumbnail": "true", "from": "manual" },
            "folder_type": "DOWNLOAD",
        })
    );
}

#[tokio::test]
async fn create_without_folder_uses_download_folder_type() {
    let (fake, cloud) = cloud_ok(vec![created("t-d")]).await;
    timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-d", CloudTaskKind::Url, Some(LINK), None),
    ))
    .await
    .unwrap();
    let body = fake.requests()[0].body.clone().unwrap();
    assert_eq!(body["folder_type"], json!("DOWNLOAD"));
    assert!(body.get("parent_id").is_none());
}

#[tokio::test]
async fn create_torrent_is_unsupported_and_sends_nothing() {
    // No torrent bytes exist on the port: the surface stays unsupported.
    let (fake, cloud) = cloud_ok(vec![]).await;
    let error = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-t", CloudTaskKind::Torrent, None, None),
    ))
    .await
    .unwrap_err();
    assert_eq!(error, DomainError::UnsupportedCapability);
    assert_eq!(fake.count(), 0);
}

#[tokio::test]
async fn create_2xx_without_task_is_unknown() {
    // The write landed but the receipt is unreadable: ambiguous, not absent.
    let (fake, cloud) = cloud_ok(vec![resp(200, json!({"upload_type": "UPLOAD_TYPE_URL"}))]).await;
    let error = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-k", CloudTaskKind::Url, Some(LINK), None),
    ))
    .await
    .unwrap_err();
    assert_eq!(error, DomainError::MutationUnknown);
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn create_5xx_is_ambiguous_and_sent_once() {
    // PV-17/PV-09: a 5xx on a write is never retried and never definite.
    let (fake, cloud) =
        cloud_ok(vec![resp(503, json!({"error": "temporarily_unavailable"}))]).await;
    let error = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-5", CloudTaskKind::Url, Some(LINK), None),
    ))
    .await
    .unwrap_err();
    assert_eq!(error, DomainError::MutationUnknown);
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn create_link_never_in_debug_or_errors() {
    // PV-12: the raw link lives only in the outbound body; adapter Debug,
    // wire Debug and every error stay free of it.
    let (fake, cloud) = cloud_ok(vec![
        created("t-r"),
        resp(404, json!({"error": "file_not_found"})),
    ])
    .await;
    let receipt = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-r", CloudTaskKind::Url, Some(LINK), None),
    ))
    .await
    .unwrap();
    let debug = format!("{cloud:?}");
    assert!(!debug.contains(LINK) && !debug.contains("topsecretlinkvalue"));
    assert!(!format!("{receipt:?}").contains(LINK));
    let failure = timed(cloud.get_task(&ACCOUNT.into(), &CloudTaskId("none".into())))
        .await
        .unwrap_err();
    assert!(!format!("{failure:?}").contains(LINK));
    let echoed = resp(
        200,
        json!({ "id": "t-r", "phase": "PHASE_TYPE_RUNNING", "params": { "url": LINK } }),
    );
    let wire = mypikpak_provider_pikpak::wire::decode_task(&echoed.body).unwrap();
    assert!(!format!("{wire:?}").contains("topsecretlinkvalue"));
    assert_eq!(fake.count(), 2);
}

fn task_row(id: &str, phase: serde_json::Value) -> serde_json::Value {
    let mut row = json!({ "id": id, "type": "offline", "name": format!("{id}.bin") });
    if let Some(phase) = phase.as_str() {
        row["phase"] = json!(phase);
    }
    row
}

#[tokio::test]
async fn list_active_uses_one_official_page() {
    // CLD-02: the active scope is one official page of 10 000, phase `in`,
    // and it never pages even when a token leaks back.
    let (fake, cloud) = cloud_ok(vec![resp(
        200,
        json!({
            "tasks": [task_row("a", json!("PHASE_TYPE_RUNNING"))],
            "next_page_token": "leaked",
            "expires_in": 30,
        }),
    )])
    .await;
    let page = timed(cloud.list_tasks(
        &ACCOUNT.into(),
        CloudListRequest {
            scope: CloudListScope::Active,
            cursor: Some("ignored".to_owned()),
        },
    ))
    .await
    .unwrap();
    assert_eq!(fake.count(), 1);
    let sent = &fake.requests()[0];
    assert_eq!(sent.method, "GET");
    assert_eq!(sent.path, "/drive/v1/tasks");
    assert_eq!(query_value(sent, "limit"), Some("10000"));
    assert_eq!(query_value(sent, "type"), Some("offline"));
    assert_eq!(query_value(sent, "thumbnail_size"), Some("SIZE_SMALL"));
    assert_eq!(query_value(sent, "page_token"), None);
    assert_eq!(
        query_value(sent, "filters"),
        Some(
            json!({"phase":{"in": CloudListScope::Active.phase_filter().unwrap()}})
                .to_string()
                .as_str()
        )
    );
    assert_eq!(
        sent.query
            .iter()
            .filter(|(key, _)| key == "with")
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>(),
        vec!["file_ids", "reference_resource"]
    );
    assert_eq!(page.tasks.len(), 1);
    assert_eq!(page.tasks[0].state, CloudTaskState::Running);
    assert_eq!(page.next_cursor, None);
}

#[tokio::test]
async fn list_completed_pages_and_rejects_duplicate_token() {
    let (fake, cloud) = cloud_ok(vec![
        resp(
            200,
            json!({ "tasks": [task_row("c", json!("PHASE_TYPE_COMPLETE"))], "next_page_token": "tok+A=" }),
        ),
        resp(200, json!({ "tasks": [], "next_page_token": "tok+A=" })),
    ])
    .await;
    let first = timed(cloud.list_tasks(
        &ACCOUNT.into(),
        CloudListRequest {
            scope: CloudListScope::Completed,
            cursor: None,
        },
    ))
    .await
    .unwrap();
    assert_eq!(first.next_cursor.as_deref(), Some("tok+A="));
    let sent = &fake.requests()[0];
    assert_eq!(query_value(sent, "limit"), Some("100"));
    assert_eq!(
        query_value(sent, "filters"),
        Some(
            json!({"phase":{"eq":"PHASE_TYPE_COMPLETE"}})
                .to_string()
                .as_str()
        )
    );
    let error = timed(cloud.list_tasks(
        &ACCOUNT.into(),
        CloudListRequest {
            scope: CloudListScope::Completed,
            cursor: Some("tok+A=".to_owned()),
        },
    ))
    .await
    .unwrap_err();
    assert_eq!(error, DomainError::DriveInvalidResponse);
    // The replayed page carries the token verbatim (percent-encoding is the
    // transport's job, PV-05).
    assert_eq!(
        query_value(&fake.requests()[1], "page_token"),
        Some("tok+A=")
    );
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn list_phase_mapping() {
    // CLD-02 phase table incl. PV-02 unknown values.
    let rows = [
        ("PENDING", "PHASE_TYPE_PENDING", CloudTaskState::Queued),
        ("RUNNING", "PHASE_TYPE_RUNNING", CloudTaskState::Running),
        ("PAUSED", "PHASE_TYPE_PAUSED", CloudTaskState::Paused),
        ("COMPLETE", "PHASE_TYPE_COMPLETE", CloudTaskState::Completed),
        ("ERROR", "PHASE_TYPE_ERROR", CloudTaskState::Failed),
        (
            "UNKNOW",
            "PHASE_TYPE_UNKNOW",
            CloudTaskState::OutcomeUnknown,
        ),
        (
            "BOGUS",
            "PHASE_TYPE_TELEPORTING",
            CloudTaskState::OutcomeUnknown,
        ),
    ];
    let body = json!({
        "tasks": rows.iter().map(|(id, phase, _)| task_row(id, json!(phase))).collect::<Vec<_>>(),
        "next_page_token": "",
    });
    let (_fake, cloud) = cloud_ok(vec![resp(200, body)]).await;
    let page = timed(cloud.list_tasks(
        &ACCOUNT.into(),
        CloudListRequest {
            scope: CloudListScope::All,
            cursor: None,
        },
    ))
    .await
    .unwrap();
    let states: Vec<_> = page.tasks.iter().map(|task| task.state).collect();
    let expected: Vec<_> = rows.iter().map(|(_, _, state)| *state).collect();
    assert_eq!(states, expected);
    // ERROR carries a stable internal code, never server text (PV-03).
    let failed = page
        .tasks
        .iter()
        .find(|t| t.state == CloudTaskState::Failed)
        .unwrap();
    assert_eq!(failed.error_code.as_deref(), Some("task_error"));
    let unknown = page.tasks.iter().find(|t| t.task_id.0 == "UNKNOW").unwrap();
    assert_eq!(unknown.error_code.as_deref(), Some("phase_unknown"));
    assert!(
        page.tasks
            .iter()
            .filter(|t| t.state == CloudTaskState::Completed)
            .all(|t| t.error_code.is_none())
    );
}

#[tokio::test]
async fn list_progress_is_clamped_permille() {
    let body = json!({
        "tasks": [
            { "id": "p1", "phase": "PHASE_TYPE_RUNNING", "progress": 55 },
            { "id": "p2", "phase": "PHASE_TYPE_RUNNING", "progress": -5 },
            { "id": "p3", "phase": "PHASE_TYPE_COMPLETE", "progress": 100 },
            { "id": "p4", "phase": "PHASE_TYPE_RUNNING", "progress": 140 },
            { "id": "p5", "phase": "PHASE_TYPE_RUNNING", "progress": "42.5" },
        ],
        "next_page_token": "",
    });
    let (_fake, cloud) = cloud_ok(vec![resp(200, body)]).await;
    let page = timed(cloud.list_tasks(
        &ACCOUNT.into(),
        CloudListRequest {
            scope: CloudListScope::All,
            cursor: None,
        },
    ))
    .await
    .unwrap();
    let permille: Vec<_> = page
        .tasks
        .iter()
        .map(|task| (task.task_id.0.as_str(), task.progress_permille))
        .collect();
    assert_eq!(
        permille,
        vec![
            ("p1", 550),
            ("p2", 0),
            ("p3", 1000),
            ("p4", 1000),
            ("p5", 425),
        ]
    );
}

#[tokio::test]
async fn list_bad_numbers_and_dates_do_not_fail_the_page() {
    // PV-01/PV-02: malformed values degrade one field; the page survives
    // and id-less rows are dropped, not fatal.
    let body = json!({
        "tasks": [
            {
                "id": "ok",
                "phase": "PHASE_TYPE_RUNNING",
                "progress": "???",
                "file_size": "oops",
                "created_time": "yesterday",
                "name": "ok.bin",
            },
            { "phase": "PHASE_TYPE_RUNNING", "name": "no-id.bin" },
            { "id": "fine", "phase": "PHASE_TYPE_PENDING", "progress": {"weird": 1}, "file_size": "2048", "created_time": "2026-01-02T03:04:05Z" },
        ],
        "next_page_token": "",
    });
    let (_fake, cloud) = cloud_ok(vec![resp(200, body)]).await;
    let page = timed(cloud.list_tasks(
        &ACCOUNT.into(),
        CloudListRequest {
            scope: CloudListScope::All,
            cursor: None,
        },
    ))
    .await
    .unwrap();
    assert_eq!(page.tasks.len(), 2);
    let broken = &page.tasks[0];
    assert_eq!(broken.task_id.0, "ok");
    assert_eq!(broken.size_bytes, None);
    assert_eq!(broken.progress_permille, 0);
    assert_eq!(broken.created_at_unix_ms, None);
    let good = &page.tasks[1];
    assert_eq!(good.size_bytes, Some(2048));
    assert_eq!(good.progress_permille, 0);
    assert_eq!(good.created_at_unix_ms, Some(1_767_323_045_000));
}

#[tokio::test]
async fn resource_status_maps_ok_limited_error_other() {
    let cases = [
        ("OK", ResourceStatus::Ok),
        ("LIMITED", ResourceStatus::Limited),
        ("ERROR", ResourceStatus::Error),
        ("WEIRD", ResourceStatus::Other),
    ];
    let responses = cases
        .iter()
        .map(|(status, _)| resp(200, json!({ "status": status })))
        .collect();
    let (fake, cloud) = cloud_ok(responses).await;
    for (wire, expected) in cases {
        let status = timed(cloud.resource_status(&ACCOUNT.into(), LINK))
            .await
            .unwrap();
        assert_eq!(status, expected, "wire {wire}");
    }
    let sent = fake.requests();
    assert_eq!(sent.len(), cases.len());
    for request in &sent {
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, "/drive/v1/resource/status");
        assert_eq!(query_value(request, "url"), Some(LINK));
        assert!(request.segments.is_empty() && request.body.is_none());
    }
}

#[tokio::test]
async fn lc36_torrent_magnet_submits_cld01_magnet_body() {
    let torrent =
        b"d8:announce1:x4:infod4:name1:a6:pieces20:\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0ee";
    let magnet = mypikpak_core::cloud::torrent_to_magnet(torrent, |_| [0xab; 20]).unwrap();
    let (fake, cloud) = cloud_ok(vec![created("t-torrent-magnet")]).await;
    let receipt = timed(cloud.create_task(
        &ACCOUNT.into(),
        create_request("op-tm", CloudTaskKind::Magnet, Some(&magnet), None),
    ))
    .await
    .unwrap();
    assert_eq!(receipt.task_id.0, "t-torrent-magnet");
    let req = &fake.requests()[0];
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/drive/v1/files");
    assert_eq!(
        req.body,
        Some(json!({
            "kind": "drive#file",
            "upload_type": "UPLOAD_TYPE_URL",
            "url": { "url": "magnet:?xt=urn:btih:abababababababababababababababababababab" },
            "params": {
                "with_thumbnail": "true",
                "from": "manual"
            },
            "folder_type": "DOWNLOAD"
        }))
    );
}

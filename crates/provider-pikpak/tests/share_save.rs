#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::{Fake, drive, resp, share_open_with, shared_file};
use mypikpak_core::share::ShareRemote;
use mypikpak_domain::{
    drive::{EntryId, MutationOutcome},
    error::DomainError,
    session::AccountScope,
};
use serde_json::json;

fn scope() -> AccountScope {
    "acct".into()
}

const SHARE_ID: &str = "SHAREID1234SHAREID1234";

use mypikpak_provider_pikpak::ApiResponse;

fn opened_ok() -> ApiResponse {
    share_open_with(
        "OK",
        vec![
            shared_file("f1", "一.mkv", "drive#file", "10"),
            shared_file("f2", "目录", "drive#folder", ""),
        ],
        "",
        Some("PT-9"),
    )
}

fn write_count(fake: &Fake, method: &str, path: &str) -> usize {
    fake.requests()
        .iter()
        .filter(|request| request.method == method && request.path == path)
        .count()
}

#[tokio::test]
async fn lc117_the_restore_sends_no_folder_and_asks_for_the_new_ids() {
    let fake = Fake::ok(vec![
        opened_ok(),
        resp(
            200,
            json!({"restore_task_id": "T1", "restore_status": "synthetic", "params": {"trace_file_ids": "{\"f1\":\"new-f1\"}"}}),
        ),
        resp(200, json!({"id": "T1", "phase": "PHASE_TYPE_COMPLETE"})),
    ]);
    let (d, delays) = drive(fake.clone());
    let saved = d
        .save(
            &scope(),
            SHARE_ID,
            None,
            &["f1".to_owned(), "f2".to_owned()],
        )
        .await
        .unwrap();
    assert_eq!(saved.created, vec![("f1".into(), EntryId("new-f1".into()))]);
    let results = saved.results;
    let requests = fake.requests();
    assert_eq!(requests[0].path, "/drive/v1/share");
    assert_eq!(requests[1].method, "POST");
    assert_eq!(requests[1].path, "/drive/v1/share/restore");
    assert_eq!(
        requests[1].body,
        Some(json!({"share_id": SHARE_ID, "pass_code_token": "PT-9",
                    "file_ids": ["f1", "f2"], "params": {"trace_file_ids": "f1,f2"}}))
    );
    assert_eq!(requests[2].path, "/drive/v1/tasks");
    assert_eq!(requests[2].segments, vec!["T1".to_owned()]);
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    assert_eq!(results[0].entry_id, EntryId("f1".into()));
    assert_eq!(results[0].name, "一.mkv");
    assert_eq!(results[1].name, "目录");
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn save_waits_for_the_restore_task() {
    let fake = Fake::ok(vec![
        opened_ok(),
        resp(200, json!({"restore_task_id": "T2"})),
        resp(200, json!({"id": "T2", "phase": "PHASE_TYPE_RUNNING"})),
        resp(200, json!({"id": "T2", "phase": "PHASE_TYPE_COMPLETE"})),
    ]);
    let (d, delays) = drive(fake.clone());
    let results = d
        .save(&scope(), SHARE_ID, None, &["f1".to_owned()])
        .await
        .unwrap()
        .results;
    assert_eq!(delays.lock().unwrap().as_slice(), &[300]);
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    // Restore always lands in the shared-files folder.
    let restore = fake
        .requests()
        .into_iter()
        .find(|request| request.path == "/drive/v1/share/restore")
        .expect("restore sent");
    assert!(restore.body.as_ref().unwrap().get("folder_id").is_none());
}

#[tokio::test]
async fn save_poll_auth_expired_is_unknown() {
    // PV-15: after the restore was accepted, polling answers never settle
    // as definite failure.
    let fake = Fake::ok(vec![
        opened_ok(),
        resp(200, json!({"restore_task_id": "T3"})),
        resp(
            401,
            json!({"error":"unauthenticated","error_code":16,"error_description":"gone"}),
        ),
    ]);
    let (d, _delays) = drive(fake.clone());
    let results = d
        .save(&scope(), SHARE_ID, None, &["f1".to_owned()])
        .await
        .unwrap()
        .results;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].outcome, MutationOutcome::Unknown);
    assert_eq!(results[0].name, "一.mkv");
    // resolve + restore + a single non-retried poll.
    assert_eq!(fake.count(), 3);
}

#[tokio::test]
async fn save_restore_5xx_is_unknown_and_sent_once() {
    let fake = Fake::ok(vec![
        opened_ok(),
        resp(500, json!({"error":"internal","error_description":""})),
    ]);
    let (d, delays) = drive(fake.clone());
    let error = d
        .save(&scope(), SHARE_ID, None, &["f1".to_owned()])
        .await
        .expect_err("PV-17: a 5xx restore is ambiguous");
    assert_eq!(error, DomainError::MutationUnknown);
    assert_eq!(write_count(&fake, "POST", "/drive/v1/share/restore"), 1);
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn save_wrong_passcode_sends_no_write() {
    let fake = Fake::ok(vec![share_open_with(
        "PASS_CODE_ERROR",
        vec![],
        "",
        Some("PT-stale"),
    )]);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .save(&scope(), SHARE_ID, Some("0000"), &["f1".to_owned()])
        .await
        .expect_err("a wrong passcode fails before any write");
    assert_eq!(error, DomainError::PasscodeInvalid);
    assert_eq!(fake.count(), 1);
    assert_eq!(write_count(&fake, "POST", "/drive/v1/share/restore"), 0);
}

#[tokio::test]
async fn save_reads_only_the_first_page() {
    // PV3-05: core resolved the full listing just before; save needs only
    // the first SHR-10 page (status + fresh pass_code_token).
    let fake = Fake::ok(vec![
        share_open_with(
            "OK",
            vec![shared_file("f1", "一.mkv", "drive#file", "10")],
            "F1",
            Some("PT-9"),
        ),
        resp(200, json!({"restore_task_id": "T1"})),
        resp(200, json!({"id": "T1", "phase": "PHASE_TYPE_COMPLETE"})),
    ]);
    let (d, _delays) = drive(fake.clone());
    let results = d
        .save(&scope(), SHARE_ID, None, &["f1".to_owned()])
        .await
        .unwrap()
        .results;
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(results[0].name, "一.mkv");
    // No follow-up GET for token F1: exactly open + restore + one poll.
    assert_eq!(fake.count(), 3);
    assert_eq!(
        fake.requests()
            .iter()
            .filter(|request| request.path == "/drive/v1/share")
            .count(),
        1
    );
}

#[tokio::test]
async fn save_without_task_id_keeps_items_unknown() {
    // SHR-11 answered 200 but the restore_status values are not proven:
    // without a task id every item stays Unknown for reconciliation.
    let fake = Fake::ok(vec![
        opened_ok(),
        resp(
            200,
            json!({"restore_status": "synthetic", "share_status": "OK"}),
        ),
    ]);
    let (d, _delays) = drive(fake.clone());
    let results = d
        .save(&scope(), SHARE_ID, None, &["f1".to_owned()])
        .await
        .unwrap()
        .results;
    assert_eq!(results[0].outcome, MutationOutcome::Unknown);
    assert_eq!(results[0].code.as_deref(), Some("ambiguous"));
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn save_own_share_400_file_restore_own_maps_to_own_error() {
    let fake = Fake::ok(vec![
        opened_ok(),
        resp(
            400,
            json!({
                "error": "file_restore_own",
                "error_code": 9,
                "error_description": "can not restore your own share"
            }),
        ),
    ]);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .save(&scope(), SHARE_ID, None, &["f1".to_owned()])
        .await
        .expect_err("400 file_restore_own must fail");
    assert_eq!(error, DomainError::ShareRestoreOwn);
    assert_eq!(write_count(&fake, "POST", "/drive/v1/share/restore"), 1);
}

#[tokio::test]
async fn lc117_the_map_comes_from_the_finished_task() {
    let fake = Fake::ok(vec![
        opened_ok(),
        resp(
            200,
            json!({"restore_task_id":"T", "params":{"trace_file_ids":"{\"f1\":\"answer\"}"}}),
        ),
        resp(
            200,
            json!({"phase":"PHASE_TYPE_COMPLETE", "params":{"trace_file_ids":"{\"f1\":\"task\"}"}}),
        ),
    ]);
    let (drive, _) = drive(fake);
    let saved = drive
        .save(&scope(), SHARE_ID, None, &["f1".into()])
        .await
        .unwrap();
    assert_eq!(saved.created, vec![("f1".into(), EntryId("task".into()))]);
}

#[tokio::test]
async fn save_uses_the_answer_map_without_a_task() {
    let fake = Fake::ok(vec![
        opened_ok(),
        resp(
            200,
            json!({"params":{"trace_file_ids":"{\"f1\":\"new-f1\"}"}}),
        ),
    ]);
    let (drive, _) = drive(fake.clone());
    let saved = drive
        .save(&scope(), SHARE_ID, None, &["f1".into()])
        .await
        .unwrap();
    assert_eq!(saved.results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(saved.created, vec![("f1".into(), EntryId("new-f1".into()))]);
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn lc116_restore_sends_plain_ids_and_maps_them_back() {
    let fake = Fake::ok(vec![
        opened_ok(),
        resp(
            200,
            json!({
                "restore_task_id": "T1",
                "params": { "trace_file_ids": "{\"f1\":\"new-f1\",\"f2\":\"new-f2\"}" }
            }),
        ),
        resp(200, json!({"id": "T1", "phase": "PHASE_TYPE_COMPLETE"})),
    ]);
    let (d, _) = drive(fake.clone());
    let saved = d
        .save(
            &scope(),
            SHARE_ID,
            None,
            &["shared:h1:f1".to_owned(), "shared:h1:f2".to_owned()],
        )
        .await
        .unwrap();
    let requests = fake.requests();
    let restore = requests
        .iter()
        .find(|request| request.path == "/drive/v1/share/restore")
        .expect("restore sent");
    let body = restore.body.as_ref().expect("restore body");
    assert_eq!(body["file_ids"], json!(["f1", "f2"]));
    assert_eq!(body["params"]["trace_file_ids"], json!("f1,f2"));
    assert!(!body.to_string().contains("shared:"));
    assert_eq!(
        saved.created,
        vec![
            ("f1".into(), EntryId("new-f1".into())),
            ("f2".into(), EntryId("new-f2".into())),
        ]
    );
    assert_eq!(saved.results.len(), 2);
    assert_eq!(saved.results[0].entry_id, EntryId("f1".into()));
    assert_eq!(saved.results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(saved.results[1].entry_id, EntryId("f2".into()));
    assert_eq!(saved.results[1].outcome, MutationOutcome::Succeeded);
}

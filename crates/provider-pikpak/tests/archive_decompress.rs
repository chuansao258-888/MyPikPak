#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! `PikPakArchive` on the ARC-01..03 route (no virtual root). All shapes are
//! synthetic.

mod archive_common;
mod common;

use archive_common::*;
use common::{Fake, query_value, resp, timed};
use mypikpak_core::cloud::ports::{ArchiveRemote, ExtractRequest};
use mypikpak_domain::{cloud::ArchiveExtractState, error::DomainError, transfers::OperationId};
use mypikpak_provider_pikpak::{ApiRequest, ApiResponse, PikPakArchive, TransportError};
use serde_json::{Value, json};

const GCID: &str = "SYNTHETICGCID";

fn build(responses: Vec<ApiResponse>) -> (Fake, PikPakArchive<Fake>) {
    let fake = Fake::ok(responses);
    (fake.clone(), PikPakArchive::new(fake))
}

fn detail() -> ApiResponse {
    resp(
        200,
        json!({
            "id": ARCHIVE_ID, "kind": "drive#file", "name": "synthetic.zip",
            "hash": "OTHERHASH", "params": { "gcid": GCID },
        }),
    )
}

fn row(path: &str, name: &str, kind: &str, size: &str) -> Value {
    json!({
        "index": 0, "filename": name, "filesize": size, "mime_type": "",
        "gcid": "", "kind": kind, "icon_link": "", "path": path,
    })
}

fn listed(current: &str, rows: Vec<Value>) -> ApiResponse {
    resp(
        200,
        json!({ "status": "OK", "status_text": "", "task_id": "list-task",
                "current_path": current, "title": "synthetic.zip", "files": rows }),
    )
}

fn accepted(task_id: &str) -> ApiResponse {
    resp(
        200,
        json!({ "status": "OK", "status_text": "", "task_id": task_id,
                "files_num": 1, "redirect_link": "" }),
    )
}

fn extraction(operation: &str, paths: &[&str]) -> ExtractRequest {
    let mut request = extract_request(operation, paths, true);
    request.target_folder_id = None;
    request
}

fn writes(requests: &[ApiRequest]) -> usize {
    requests
        .iter()
        .filter(|request| request.path == "/decompress/v1/decompress")
        .count()
}

#[tokio::test]
async fn listing_routes_to_arc01_with_the_exact_body() {
    let (fake, archive) = build(vec![
        detail(),
        listed(
            "docs/sub/",
            vec![
                row("docs/sub/deep", "deep", "drive#folder", ""),
                row("docs/sub/a.txt", "a.txt", "drive#file", "64"),
                row("elsewhere", "..", "drive#file", "1"),
            ],
        ),
    ]);
    let page = timed(archive.list_entries(&"acct".into(), list_request("docs/sub", None, true)))
        .await
        .unwrap();
    assert!(page.uses_default_destination);
    assert!(page.next_cursor.is_none());
    assert_eq!(page.archive_name, "synthetic.zip");
    assert_eq!(
        page.entries
            .iter()
            .map(|entry| (entry.path.as_str(), entry.is_directory, entry.size_bytes))
            .collect::<Vec<_>>(),
        vec![("docs/sub/deep", true, 0), ("docs/sub/a.txt", false, 64)]
    );
    let requests = fake.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].segments, vec![ARCHIVE_ID.to_string()]);
    assert!(requests[0].query.is_empty());
    assert_eq!(requests[1].method, "POST");
    assert_eq!(requests[1].path, "/decompress/v1/list");
    assert!(requests[1].query.is_empty());
    assert_eq!(
        requests[1].body,
        Some(json!({ "gcid": GCID, "path": "docs/sub/",
                     "file_id": ARCHIVE_ID, "password": PASSWORD }))
    );
}

#[tokio::test]
async fn gcid_falls_back_to_the_file_hash_and_is_required() {
    let (fake, archive) = build(vec![
        resp(200, json!({ "id": ARCHIVE_ID, "hash": "HASHGCID" })),
        listed("", vec![]),
    ]);
    timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap();
    assert_eq!(
        fake.requests()[1].body.as_ref().unwrap()["gcid"],
        json!("HASHGCID")
    );

    let (fake, archive) = build(vec![resp(200, json!({ "id": ARCHIVE_ID, "params": {} }))]);
    let error = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::DriveInvalidResponse);
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn list_answers_are_read_from_status_path_and_folder() {
    let failure = |status: &str| {
        resp(
            200,
            json!({ "status": status, "files": [], "task_id": "",
                    "current_path": "", "title": "" }),
        )
    };
    for (answer, expected) in [
        (
            failure("PASS_WORD_EMPTY"),
            DomainError::ArchivePasswordRequired,
        ),
        (
            failure("PASS_WORD_ERROR"),
            DomainError::ArchivePasswordIncorrect,
        ),
        (failure("SOMETHING_ELSE"), DomainError::DriveInvalidResponse),
        (listed("other", vec![]), DomainError::DriveInvalidResponse),
        (
            listed("", vec![row("x/a.txt", "a.txt", "drive#file", "1")]),
            DomainError::DriveInvalidResponse,
        ),
    ] {
        let (_fake, archive) = build(vec![detail(), answer]);
        let error = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
            .await
            .unwrap_err();
        assert_eq!(error, expected);
    }
}

#[tokio::test]
async fn invalid_file_format_is_corrupted_and_the_list_is_not_retried() {
    let failure = resp(
        200,
        json!({ "status": "INVALID_FILE_FORMAT", "files": [], "task_id": "",
                "current_path": "", "title": "" }),
    );
    let (fake, archive) = build(vec![detail(), failure]);
    let error = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::ArchiveCorrupted);
    let requests = fake.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.path == "/decompress/v1/list")
            .count(),
        1
    );
}

#[tokio::test]
async fn current_path_allows_only_boundary_slashes() {
    for (requested, current) in [
        ("", ""),
        ("", "/"),
        ("folder", "folder"),
        ("folder", "folder/"),
        ("folder", "/folder"),
        ("folder", "/folder/"),
        ("folder/sub", "folder/sub"),
        ("folder/sub", "/folder/sub/"),
    ] {
        let (_fake, archive) = build(vec![detail(), listed(current, vec![])]);
        let page =
            timed(archive.list_entries(&"acct".into(), list_request(requested, None, false))).await;
        assert!(page.is_ok(), "{requested:?} answered as {current:?}");
    }
    for (requested, current) in [
        ("", "//"),
        ("", "/folder/"),
        ("folder", "/"),
        ("folder", "/other/"),
        ("folder", "//folder"),
        ("folder", "folder//"),
        ("folder", "//folder/"),
        ("folder", "/folder//"),
        ("folder", "../folder/"),
        ("folder", "/folder/../"),
        ("folder", "/./folder/"),
        ("folder/sub", "/folder//sub/"),
    ] {
        let (_fake, archive) = build(vec![detail(), listed(current, vec![])]);
        let error =
            timed(archive.list_entries(&"acct".into(), list_request(requested, None, false)))
                .await
                .unwrap_err();
        assert_eq!(
            error,
            DomainError::DriveInvalidResponse,
            "{requested:?} answered as {current:?}"
        );
    }
}

#[tokio::test]
async fn member_paths_stay_exact_and_relative() {
    for (path, kind) in [
        ("/folder/a", "drive#file"),
        ("folder/a/", "drive#file"),
        ("folder/a/", "drive#folder"),
        ("/folder/a/", "drive#folder"),
    ] {
        let answer = listed("/folder/", vec![row(path, "a", kind, "")]);
        let (_fake, archive) = build(vec![detail(), answer]);
        let page =
            timed(archive.list_entries(&"acct".into(), list_request("folder", None, false))).await;
        assert!(page.is_ok(), "{path} {kind}");
    }
    for (path, kind) in [
        ("//folder/a", "drive#file"),
        ("folder/a//", "drive#file"),
        ("folder/../a", "drive#file"),
        ("../folder/a", "drive#file"),
        ("folder//a", "drive#file"),
        ("other/a", "drive#file"),
    ] {
        let answer = listed("/folder/", vec![row(path, "a", kind, "")]);
        let (_fake, archive) = build(vec![detail(), answer]);
        let error =
            timed(archive.list_entries(&"acct".into(), list_request("folder", None, false)))
                .await
                .unwrap_err();
        assert_eq!(error, DomainError::DriveInvalidResponse, "{path} {kind}");
    }
}

#[tokio::test]
async fn the_default_route_has_no_cursor() {
    let (fake, archive) = build(vec![detail()]);
    let error = timed(archive.list_entries(&"acct".into(), list_request("", Some("p"), false)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::InvalidInput);
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn submission_sends_the_listed_rows_once_in_selection_order() {
    let root = row("a.txt", "a.txt", "drive#file", "1");
    let nested = row("docs/b.txt", "b.txt", "drive#file", "2");
    let folder = row("docs", "docs", "drive#folder", "");
    let (fake, archive) = build(vec![
        detail(),
        listed("/docs/", vec![nested.clone()]),
        listed("/", vec![root.clone(), folder]),
        accepted("unzip-1"),
    ]);
    let receipt =
        timed(archive.start_extract(&"acct".into(), extraction("op-1", &["docs/b.txt", "a.txt"])))
            .await
            .unwrap();
    assert_eq!(receipt.extract_id, "unzip-1");
    let requests = fake.requests();
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[1].body.as_ref().unwrap()["path"], json!("docs/"));
    assert_eq!(requests[2].body.as_ref().unwrap()["path"], json!(""));
    assert_eq!(requests[3].method, "POST");
    assert_eq!(requests[3].path, "/decompress/v1/decompress");
    assert!(requests[3].query.is_empty());
    assert_eq!(
        requests[3].body,
        Some(
            json!({ "gcid": GCID, "password": PASSWORD, "file_id": ARCHIVE_ID,
                     "files": [nested, root], "default_parent": true })
        )
    );
    assert!(!format!("{archive:?}").contains(PASSWORD));
}

#[tokio::test]
async fn unverified_selections_send_no_write() {
    let good = row("a.txt", "a.txt", "drive#file", "1");
    for (rows, paths, expected) in [
        (
            vec![good.clone()],
            vec!["a.txt", "gone.txt"],
            DomainError::InvalidInput,
        ),
        (
            vec![good.clone(), good.clone()],
            vec!["a.txt"],
            DomainError::InvalidInput,
        ),
        (
            vec![row("b/a.txt", "a.txt", "drive#file", "1")],
            vec!["a.txt"],
            DomainError::DriveInvalidResponse,
        ),
    ] {
        let (fake, archive) = build(vec![detail(), listed("", rows)]);
        let error = timed(archive.start_extract(&"acct".into(), extraction("op-m", &paths)))
            .await
            .unwrap_err();
        assert_eq!(error, expected);
        assert_eq!(writes(&fake.requests()), 0);
    }
}

#[tokio::test]
async fn a_destination_for_the_other_route_conflicts_before_any_write() {
    // The listing used the default destination; a root appeared since.
    let (fake, archive) = build(vec![meta()]);
    let error = timed(archive.start_extract(&"acct".into(), extraction("op-r", &["a.txt"])))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::RequestConflict);
    assert_eq!(fake.count(), 1);

    let (fake, archive) = build(vec![detail()]);
    let error =
        timed(archive.start_extract(&"acct".into(), extract_request("op-t", &["a.txt"], false)))
            .await
            .unwrap_err();
    assert_eq!(error, DomainError::RequestConflict);
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn ambiguous_submissions_are_unknown_and_never_replayed() {
    let answers = [
        Ok(resp(502, json!({}))),
        Ok(resp(408, json!({}))),
        Err(TransportError),
        Ok(resp(200, json!({ "status": "OK", "task_id": "" }))),
        Ok(resp(
            200,
            json!({ "status": "SOMETHING_NEW", "task_id": "t" }),
        )),
    ];
    for answer in answers {
        let fake = Fake::make(vec![
            Ok(detail()),
            Ok(listed("", vec![row("a.txt", "a.txt", "drive#file", "1")])),
            answer,
        ]);
        let archive = PikPakArchive::new(fake.clone());
        let error = timed(archive.start_extract(&"acct".into(), extraction("op-u", &["a.txt"])))
            .await
            .unwrap_err();
        assert_eq!(error, DomainError::OutcomeUnknown);
        assert_eq!(writes(&fake.requests()), 1);
        // No receipt: status stays unknown without a request.
        let error = timed(archive.get_extract_status(&"acct".into(), &OperationId("op-u".into())))
            .await
            .unwrap_err();
        assert_eq!(error, DomainError::TaskNotFound);
        assert_eq!(fake.count(), 3);
    }
}

#[tokio::test]
async fn progress_follows_the_recorded_route_and_account() {
    let (fake, archive) = build(vec![
        detail(),
        listed("", vec![row("a.txt", "a.txt", "drive#file", "1")]),
        accepted("unzip-2"),
        resp(
            200,
            json!({ "phase": "PHASE_TYPE_RUNNING", "progress": 40 }),
        ),
        resp(
            200,
            json!({ "phase": "PHASE_TYPE_COMPLETE", "progress": 100 }),
        ),
    ]);
    timed(archive.start_extract(&"acct".into(), extraction("op-p", &["a.txt"])))
        .await
        .unwrap();
    let operation = OperationId("op-p".into());
    let error = timed(archive.get_extract_status(&"other".into(), &operation))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::TaskNotFound);
    assert_eq!(fake.count(), 3);
    for expected in [
        ArchiveExtractState::Extracting,
        ArchiveExtractState::Completed,
    ] {
        let status = timed(archive.get_extract_status(&"acct".into(), &operation))
            .await
            .unwrap();
        assert_eq!(status.state, expected);
    }
    // No re-routing read: each poll is exactly the ARC-03 request.
    let requests = fake.requests();
    assert_eq!(requests.len(), 5);
    for request in &requests[3..] {
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, "/decompress/v1/progress");
        assert!(request.segments.is_empty());
        assert_eq!(query_value(request, "task_id"), Some("unzip-2"));
    }
}

#[tokio::test]
async fn progress_maps_error_phase_to_failed_and_unknown_to_outcome_unknown() {
    let (fake, archive) = build(vec![
        detail(),
        listed("", vec![row("a.txt", "a.txt", "drive#file", "1")]),
        accepted("unzip-err"),
        resp(200, json!({ "phase": "PHASE_TYPE_ERROR", "progress": 10 })),
        resp(200, json!({ "phase": "PHASE_TYPE_UNKNOW", "progress": 10 })),
    ]);
    timed(archive.start_extract(&"acct".into(), extraction("op-err", &["a.txt"])))
        .await
        .unwrap();
    let operation = OperationId("op-err".into());
    for expected in [
        ArchiveExtractState::Failed,
        ArchiveExtractState::OutcomeUnknown,
    ] {
        let status = timed(archive.get_extract_status(&"acct".into(), &operation))
            .await
            .unwrap();
        assert_eq!(status.state, expected);
    }
    assert_eq!(fake.count(), 5);
}

#[tokio::test]
async fn lc28_root_with_folder_rows_and_three_levels_send_trailing_slash() {
    let (fake, archive) = build(vec![
        detail(),
        listed(
            "",
            vec![
                row("图片/", "图片", "drive#folder", "0"),
                row("a.txt", "a.txt", "drive#file", "10"),
            ],
        ),
        detail(),
        listed(
            "图片/",
            vec![row("图片/二层/", "二层", "drive#folder", "0")],
        ),
        detail(),
        listed(
            "/图片/二层/",
            vec![row("图片/二层/c.jpg", "c.jpg", "drive#file", "99")],
        ),
    ]);

    let root = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap();
    assert_eq!(
        root.entries
            .iter()
            .map(|entry| (entry.path.as_str(), entry.is_directory, entry.size_bytes))
            .collect::<Vec<_>>(),
        vec![("图片", true, 0), ("a.txt", false, 10)]
    );

    let level1 = timed(archive.list_entries(&"acct".into(), list_request("图片", None, false)))
        .await
        .unwrap();
    assert_eq!(
        level1
            .entries
            .iter()
            .map(|entry| (entry.path.as_str(), entry.is_directory))
            .collect::<Vec<_>>(),
        vec![("图片/二层", true)]
    );

    let level2 =
        timed(archive.list_entries(&"acct".into(), list_request("图片/二层", None, false)))
            .await
            .unwrap();
    assert_eq!(
        level2
            .entries
            .iter()
            .map(|entry| (entry.path.as_str(), entry.is_directory, entry.size_bytes))
            .collect::<Vec<_>>(),
        vec![("图片/二层/c.jpg", false, 99)]
    );

    let requests = fake.requests();
    assert_eq!(requests[1].body.as_ref().unwrap()["path"], json!(""));
    assert_eq!(requests[3].body.as_ref().unwrap()["path"], json!("图片/"));
    assert_eq!(
        requests[5].body.as_ref().unwrap()["path"],
        json!("图片/二层/")
    );
}

#[tokio::test]
async fn lc28_submit_of_nested_selection_sends_raw_folder_and_file_rows() {
    let nested_folder = row("图片/二层/", "二层", "drive#folder", "0");
    let deep_file = row("图片/二层/c.jpg", "c.jpg", "drive#file", "99");
    let (fake, archive) = build(vec![
        detail(),
        listed("图片/", vec![nested_folder.clone()]),
        listed("图片/二层/", vec![deep_file.clone()]),
        accepted("unzip-nested"),
    ]);

    let receipt = timed(archive.start_extract(
        &"acct".into(),
        extraction("op-nested", &["图片/二层", "图片/二层/c.jpg"]),
    ))
    .await
    .unwrap();
    assert_eq!(receipt.extract_id, "unzip-nested");
    let requests = fake.requests();
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[1].body.as_ref().unwrap()["path"], json!("图片/"));
    assert_eq!(
        requests[2].body.as_ref().unwrap()["path"],
        json!("图片/二层/")
    );
    assert_eq!(
        requests[3].body,
        Some(json!({
            "gcid": GCID,
            "password": PASSWORD,
            "file_id": ARCHIVE_ID,
            "files": [nested_folder, deep_file],
            "default_parent": true,
        }))
    );
}

#[tokio::test]
async fn lc28_mismatched_row_is_skipped_and_logged_by_shape_only() {
    let (fake, archive) = build(vec![
        detail(),
        listed(
            "",
            vec![
                row("a.txt", "a.txt", "drive#file", "12"),
                row("//secret-folder/", "secret-folder", "drive#folder", "0"),
                row(
                    "other/secret-file.bin",
                    "secret-file.bin",
                    "drive#file",
                    "5",
                ),
            ],
        ),
        detail(),
        listed(
            "",
            vec![row("other/only-bad.bin", "only-bad.bin", "drive#file", "5")],
        ),
    ]);

    let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = lines.clone();
    let archive = archive.with_diag(move |line| sink.lock().unwrap().push(line));
    let page = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap();
    assert_eq!(
        page.entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        vec!["a.txt"]
    );
    let lines = lines.lock().unwrap().clone();
    let shape_lines: Vec<&String> = lines
        .iter()
        .filter(|line| {
            line.contains("dir=") && line.contains("leading=") && line.contains("trailing=")
        })
        .collect();
    assert_eq!(
        shape_lines.len(),
        2,
        "expected 2 shape lines, got {lines:?}"
    );
    assert!(
        shape_lines.iter().any(|line| line.contains("dir=true")
            && line.contains("leading=2")
            && line.contains("trailing=1")),
        "{shape_lines:?}"
    );
    assert!(
        shape_lines.iter().any(|line| line.contains("dir=false")
            && line.contains("leading=0")
            && line.contains("trailing=0")),
        "{shape_lines:?}"
    );
    for line in &lines {
        assert!(!line.contains("secret-folder"), "{line}");
        assert!(!line.contains("secret-file.bin"), "{line}");
        assert!(!line.contains("other"), "{line}");
    }

    let error = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::DriveInvalidResponse);
    assert_eq!(fake.count(), 4);
}

#[tokio::test]
async fn lc30_progress_returns_terminal_file_id_when_completed() {
    let (_fake, archive) = build(vec![
        detail(),
        listed("", vec![row("a.txt", "a.txt", "drive#file", "1")]),
        accepted("unzip-lc30"),
        resp(
            200,
            json!({ "phase": "PHASE_TYPE_RUNNING", "progress": 50, "file_id": "" }),
        ),
        resp(
            200,
            json!({ "phase": "PHASE_TYPE_COMPLETE", "progress": 100, "file_id": "out-folder-9" }),
        ),
    ]);
    timed(archive.start_extract(&"acct".into(), extraction("op-lc30", &["a.txt"])))
        .await
        .unwrap();
    let operation = OperationId("op-lc30".into());

    let running = timed(archive.get_extract_status(&"acct".into(), &operation))
        .await
        .unwrap();
    assert_eq!(running.state, ArchiveExtractState::Extracting);
    assert_eq!(running.result_folder_id, None);
    assert_eq!(running.progress, Some(50));

    let done = timed(archive.get_extract_status(&"acct".into(), &operation))
        .await
        .unwrap();
    assert_eq!(done.state, ArchiveExtractState::Completed);
    assert_eq!(done.result_folder_id.as_deref(), Some("out-folder-9"));
    assert_eq!(done.progress, Some(100));
}

#[tokio::test]
async fn lc131_file_list_timeout_retries_and_recovers() {
    let timeout = resp(
        200,
        json!({
            "status": "FILE_LIST_TIMEOUT",
            "status_text": "Timed out, please try again later",
            "files": [],
            "task_id": "",
            "current_path": "",
            "title": ""
        }),
    );
    let (fake, archive) = build(vec![
        detail(),
        timeout,
        listed("", vec![row("a.txt", "a.txt", "drive#file", "1")]),
    ]);
    let page = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].path, "a.txt");
    let requests = fake.requests();
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.path == "/decompress/v1/list")
            .count(),
        2
    );
}

#[tokio::test]
async fn lc131_three_file_list_timeouts_return_archive_not_ready() {
    let timeout = || {
        resp(
            200,
            json!({
                "status": "FILE_LIST_TIMEOUT",
                "status_text": "Timed out, please try again later",
                "files": [],
                "task_id": "",
                "current_path": "",
                "title": ""
            }),
        )
    };
    let (fake, archive) = build(vec![detail(), timeout(), timeout(), timeout()]);
    let error = timed(archive.list_entries(&"acct".into(), list_request("", None, false)))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::ArchiveNotReady);
    let requests = fake.requests();
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.path == "/decompress/v1/list")
            .count(),
        3
    );
}

#[tokio::test]
async fn lc131_timeout_before_submit_returns_not_ready_without_write() {
    let timeout = || {
        resp(
            200,
            json!({
                "status": "FILE_LIST_TIMEOUT",
                "status_text": "Timed out, please try again later",
                "files": [],
                "task_id": "",
                "current_path": "",
                "title": ""
            }),
        )
    };
    let (fake, archive) = build(vec![detail(), timeout(), timeout(), timeout()]);
    let error = timed(archive.start_extract(&"acct".into(), extraction("op-lc131", &["a.txt"])))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::ArchiveNotReady);
    let requests = fake.requests();
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.path == "/decompress/v1/list")
            .count(),
        3
    );
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.path == "/decompress/v1/decompress")
            .count(),
        0
    );
}

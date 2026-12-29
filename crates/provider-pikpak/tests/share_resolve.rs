#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::{Fake, drive, resp, share_open, share_open_with, shared_file};
use mypikpak_core::share::ShareRemote;
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    session::AccountScope,
    share::{
        ExternalShareSnapshot, ExternalUnavailableReason, ResolveOutcome, SharedFileItem, SharedRef,
    },
};
use mypikpak_provider_pikpak::{ApiHost, RESOLVE_PAGE_CAP};
use serde_json::json;

fn scope() -> AccountScope {
    "acct".into()
}

const SHARE_ID: &str = "SHAREID1234SHAREID1234";

fn snapshot(items: Vec<SharedFileItem>) -> ExternalShareSnapshot {
    ExternalShareSnapshot {
        handle: None,
        title_label: Some("synthetic-title".into()),
        items,
    }
}

fn one_file() -> Vec<serde_json::Value> {
    vec![shared_file("fx", "影片.mp4", "drive#file", "1234")]
}

fn expected_ok() -> ResolveOutcome {
    ResolveOutcome::Ok(snapshot(vec![SharedFileItem {
        id: "fx".into(),
        name: "影片.mp4".into(),
        kind: "file".into(),
        size_bytes: Some(1234),
    }]))
}

fn assert_snapshot_matches(
    got_snap: &ExternalShareSnapshot,
    expected_snap: &ExternalShareSnapshot,
) {
    let handle = got_snap
        .handle
        .as_deref()
        .expect("resolved snapshot must carry a handle");
    assert!(!handle.is_empty());
    assert_eq!(got_snap.title_label, expected_snap.title_label);
    assert_eq!(got_snap.items.len(), expected_snap.items.len());
    for (got, expected) in got_snap.items.iter().zip(&expected_snap.items) {
        let parsed = SharedRef::parse(&EntryId(got.id.clone()))
            .expect("resolved item id must be a SharedRef");
        assert_eq!(parsed.handle, handle);
        assert_eq!(parsed.file_id, expected.id);
        assert_eq!(got.name, expected.name);
        assert_eq!(got.kind, expected.kind);
        assert_eq!(got.size_bytes, expected.size_bytes);
    }
}

fn assert_expected_ok(outcome: &ResolveOutcome) {
    let ResolveOutcome::Ok(got_snap) = outcome else {
        panic!("expected ResolveOutcome::Ok, got {outcome:?}");
    };
    let ResolveOutcome::Ok(expected_snap) = expected_ok() else {
        unreachable!();
    };
    assert_snapshot_matches(got_snap, &expected_snap);
}

#[tokio::test]
async fn resolve_every_documented_status() {
    let cases: Vec<(&str, Result<ResolveOutcome, DomainError>)> = vec![
        ("OK", Ok(expected_ok())),
        ("PASS_CODE_EMPTY", Ok(ResolveOutcome::PasscodeRequired)),
        ("PASS_CODE_ERROR", Err(DomainError::PasscodeInvalid)),
        (
            "EXPIRED",
            Ok(ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::Expired,
            }),
        ),
        (
            "DELETED",
            Ok(ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::Revoked,
            }),
        ),
        (
            "NOT_FOUND",
            Ok(ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::NotFound,
            }),
        ),
        (
            "AUDITING",
            Ok(ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::NotFound,
            }),
        ),
        ("MAX_RESTORE_COUNT", Ok(expected_ok())),
        (
            "SENSITIVE_RESOURCE",
            Ok(ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::NotFound,
            }),
        ),
        (
            "SENSITIVE_WORD",
            Ok(ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::NotFound,
            }),
        ),
        (
            "PROHIBITED",
            Ok(ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::NotFound,
            }),
        ),
        (
            "SHARE_STATUS_UNLISTED",
            Err(DomainError::DriveInvalidResponse),
        ),
    ];
    for (status, expected) in cases {
        // A NOT_FOUND answer triggers the one allowed fallback (PV3-01): the
        // phrase lookup, which also reports the code as missing here.
        let mut responses = vec![share_open_with(status, one_file(), "", Some("PT"))];
        let requests_expected = if status == "NOT_FOUND" {
            responses.push(resp(
                400,
                json!({"error": "phrase_not_exists_in_share", "error_description": ""}),
            ));
            2
        } else {
            1
        };
        let fake = Fake::ok(responses);
        let (d, _delays) = drive(fake.clone());
        let result = d.resolve(&scope(), SHARE_ID, None).await;
        match (expected, result) {
            (Ok(ResolveOutcome::Ok(expected_snap)), Ok(ResolveOutcome::Ok(got_snap))) => {
                assert_snapshot_matches(&got_snap, &expected_snap);
            }
            (Ok(outcome), Ok(got)) => assert_eq!(got, outcome, "share_status {status}"),
            (Ok(_), Err(got)) => {
                panic!("share_status {status}: unexpected failure {got:?}")
            }
            (Err(_), Ok(got)) => {
                panic!("share_status {status}: unexpected success {got:?}")
            }
            (Err(expected), Err(got)) => {
                assert_eq!(got, expected, "share_status {status} must fail")
            }
        }
        assert_eq!(fake.count(), requests_expected, "share_status {status}");
        let request = &fake.requests()[0];
        assert_eq!(request.path, "/drive/v1/share");
        assert_eq!(
            request.query[2],
            ("share_id".to_owned(), SHARE_ID.to_owned())
        );
    }
}

#[tokio::test]
async fn resolve_200_with_not_found_status_is_unavailable() {
    // API-I11: a nonexistent share answers HTTP 200 with a full object.
    // The single NOT_FOUND fallback (PV3-01) also reports the code missing.
    let fake = Fake::ok(vec![
        share_open("NOT_FOUND", vec![], ""),
        resp(
            400,
            json!({"error": "phrase_not_exists_in_share", "error_description": ""}),
        ),
    ]);
    let (d, _delays) = drive(fake.clone());
    let outcome = d.resolve(&scope(), SHARE_ID, None).await.unwrap();
    assert_eq!(
        outcome,
        ResolveOutcome::Unavailable {
            reason: ExternalUnavailableReason::NotFound
        }
    );
}

#[tokio::test]
async fn resolve_passcode_required_then_ok() {
    let fake = Fake::ok(vec![
        share_open("PASS_CODE_EMPTY", vec![], ""),
        share_open_with("OK", one_file(), "", Some("PT-9")),
    ]);
    let (d, _delays) = drive(fake.clone());
    let first = d.resolve(&scope(), SHARE_ID, None).await.unwrap();
    assert_eq!(first, ResolveOutcome::PasscodeRequired);
    let second = d.resolve(&scope(), SHARE_ID, Some("4321")).await.unwrap();
    assert_expected_ok(&second);
    let requests = fake.requests();
    assert_eq!(requests[0].query.len(), 3);
    assert_eq!(
        requests[1].query,
        vec![
            ("limit".to_owned(), "100".to_owned()),
            ("thumbnail_size".to_owned(), "SIZE_LARGE".to_owned()),
            ("share_id".to_owned(), SHARE_ID.to_owned()),
            ("pass_code".to_owned(), "4321".to_owned())
        ]
    );
}

#[tokio::test]
async fn resolve_reads_all_file_pages() {
    let fake = Fake::ok(vec![
        share_open_with(
            "OK",
            vec![
                shared_file("f1", "一", "drive#file", ""),
                shared_file("f2", "二", "drive#folder", ""),
            ],
            "F1",
            Some("PT-1"),
        ),
        share_open("OK", vec![shared_file("f3", "三", "drive#file", "")], "F2"),
        share_open("OK", vec![shared_file("f4", "四", "drive#file", "")], ""),
    ]);
    let (d, _delays) = drive(fake.clone());
    let outcome = d.resolve(&scope(), SHARE_ID, None).await.unwrap();
    let ResolveOutcome::Ok(snapshot) = outcome else {
        panic!("expected an open share listing");
    };
    assert_eq!(
        snapshot
            .items
            .iter()
            .map(|item| SharedRef::parse(&EntryId(item.id.clone()))
                .expect("item id must be SharedRef")
                .file_id)
            .collect::<Vec<_>>(),
        vec![
            "f1".to_owned(),
            "f2".to_owned(),
            "f3".to_owned(),
            "f4".to_owned()
        ]
    );
    assert_eq!(snapshot.items[1].kind, "folder");
    assert_eq!(fake.count(), 3);
    assert_eq!(
        fake.requests()[1].query[3],
        ("page_token".to_owned(), "F1".to_owned())
    );

    // A token the walk already consumed is a cycle, not a continuation.
    let cycling = Fake::ok(vec![
        share_open("OK", vec![shared_file("f1", "一", "drive#file", "")], "F1"),
        share_open("OK", vec![shared_file("f2", "二", "drive#file", "")], "F1"),
    ]);
    let (cycled, _delays) = drive(cycling.clone());
    let error = cycled
        .resolve(&scope(), SHARE_ID, None)
        .await
        .expect_err("duplicate page tokens are rejected");
    assert_eq!(error, DomainError::DriveInvalidResponse);
}

#[tokio::test]
async fn resolve_page_cap_is_bounded() {
    let responses = (0..RESOLVE_PAGE_CAP)
        .map(|index| share_open("OK", vec![], &format!("T{index}")))
        .collect();
    let fake = Fake::ok(responses);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .resolve(&scope(), SHARE_ID, None)
        .await
        .expect_err("the file-page walk is bounded by the named cap");
    assert_eq!(error, DomainError::DrivePaginationLimit);
    assert_eq!(fake.count(), RESOLVE_PAGE_CAP);
}

#[tokio::test]
async fn resolve_phrase_code_path() {
    let fake = Fake::ok(vec![
        resp(
            200,
            json!({"data": {"items": [{"share_id": SHARE_ID, "phrase": "kick-2026"}]}}),
        ),
        share_open("OK", one_file(), ""),
    ]);
    let (d, _delays) = drive(fake.clone());
    let outcome = d.resolve(&scope(), "kick-2026", None).await.unwrap();
    assert_expected_ok(&outcome);
    let requests = fake.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].host, ApiHost::Drive);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/phrase/v1/content/list");
    assert_eq!(
        requests[0].query,
        vec![
            ("type".to_owned(), "share".to_owned()),
            ("phrase".to_owned(), "kick-2026".to_owned())
        ]
    );
    assert_eq!(
        requests[1].query[2],
        ("share_id".to_owned(), SHARE_ID.to_owned())
    );
}

#[tokio::test]
async fn resolve_unknown_phrase_is_not_found() {
    // SHR-20 LIVE: unknown codes answer 4xx {error: phrase_not_exists_in_share};
    // the one allowed fallback (PV3-01) then reads the code as a share id
    // and gets NOT_FOUND.
    let fake = Fake::ok(vec![
        resp(
            400,
            json!({"error": "phrase_not_exists_in_share", "error_description": "synthetic"}),
        ),
        share_open("NOT_FOUND", vec![], ""),
    ]);
    let (d, delays) = drive(fake.clone());
    let outcome = d.resolve(&scope(), "kick-2026", None).await.unwrap();
    assert_eq!(
        outcome,
        ResolveOutcome::Unavailable {
            reason: ExternalUnavailableReason::NotFound
        }
    );
    assert_eq!(fake.count(), 2);
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn resolve_unrecognized_phrase_shape_is_invalid() {
    // The positive phrase shape is NOT_PROVEN; an answer without any share
    // id key is reported as an invalid response, never guessed.
    let fake = Fake::ok(vec![resp(200, json!({"unexpected": {"deep": 1}}))]);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .resolve(&scope(), "kick-2026", None)
        .await
        .expect_err("unknown positive shapes are invalid");
    assert_eq!(error, DomainError::DriveInvalidResponse);
}

#[tokio::test]
async fn id_with_dash_and_underscore_uses_the_share_path() {
    // PV3-01: real share ids contain `-` and `_`; a >= 20-char code of the
    // shared alphabet is opened directly, never via the phrase lookup.
    let code = "UGa-b_Cd1234567890ABCDEF";
    let fake = Fake::ok(vec![share_open("OK", one_file(), "")]);
    let (d, _delays) = drive(fake.clone());
    let outcome = d.resolve(&scope(), code, None).await.unwrap();
    assert_expected_ok(&outcome);
    assert_eq!(fake.count(), 1);
    assert_eq!(fake.requests()[0].path, "/drive/v1/share");
    assert_eq!(
        fake.requests()[0].query[2],
        ("share_id".to_owned(), code.to_owned())
    );
}

#[tokio::test]
async fn short_phrase_uses_the_phrase_path() {
    let fake = Fake::ok(vec![
        resp(
            200,
            json!({"data": {"items": [{"share_id": SHARE_ID, "phrase": "hi-9"}]}}),
        ),
        share_open("OK", one_file(), ""),
    ]);
    let (d, _delays) = drive(fake.clone());
    let outcome = d.resolve(&scope(), "hi-9", None).await.unwrap();
    assert_expected_ok(&outcome);
    let requests = fake.requests();
    assert_eq!(requests[0].path, "/phrase/v1/content/list");
    assert_eq!(requests[1].path, "/drive/v1/share");
    assert_eq!(
        requests[1].query[2],
        ("share_id".to_owned(), SHARE_ID.to_owned())
    );
}

#[tokio::test]
async fn long_phrase_falls_back_to_phrase_once() {
    // A >= 20-char custom phrase is guessed as an id first; a NOT_FOUND
    // answer on the share path tries the phrase path exactly once.
    let code = "MY-LONG-PHRASE-CODE-2026-X";
    let fake = Fake::ok(vec![
        share_open("NOT_FOUND", vec![], ""),
        resp(200, json!({"data": {"items": [{"share_id": SHARE_ID}]}})),
        share_open("OK", one_file(), ""),
    ]);
    let (d, _delays) = drive(fake.clone());
    let outcome = d.resolve(&scope(), code, None).await.unwrap();
    assert_expected_ok(&outcome);
    let requests = fake.requests();
    let paths: Vec<_> = requests
        .iter()
        .map(|request| request.path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![
            "/drive/v1/share",
            "/phrase/v1/content/list",
            "/drive/v1/share"
        ]
    );
    assert_eq!(
        requests[0].query[2],
        ("share_id".to_owned(), code.to_owned())
    );
    assert_eq!(
        requests[2].query[2],
        ("share_id".to_owned(), SHARE_ID.to_owned())
    );
}

#[tokio::test]
async fn short_id_falls_back_to_share_once() {
    // A short real share id is guessed as a phrase first; a phrase miss
    // tries the share path exactly once.
    let code = "UGshort123id";
    let fake = Fake::ok(vec![
        resp(
            400,
            json!({"error": "phrase_not_exists_in_share", "error_description": ""}),
        ),
        share_open("OK", one_file(), ""),
    ]);
    let (d, _delays) = drive(fake.clone());
    let outcome = d.resolve(&scope(), code, None).await.unwrap();
    assert_expected_ok(&outcome);
    let requests = fake.requests();
    let paths: Vec<_> = requests
        .iter()
        .map(|request| request.path.as_str())
        .collect();
    assert_eq!(paths, vec!["/phrase/v1/content/list", "/drive/v1/share"]);
}

#[tokio::test]
async fn both_missing_is_not_found_with_two_requests() {
    let code = "MY-LONG-PHRASE-CODE-2026-X";
    let fake = Fake::ok(vec![
        share_open("NOT_FOUND", vec![], ""),
        resp(
            400,
            json!({"error": "phrase_not_exists_in_share", "error_description": ""}),
        ),
    ]);
    let (d, _delays) = drive(fake.clone());
    let outcome = d.resolve(&scope(), code, None).await.unwrap();
    assert_eq!(
        outcome,
        ResolveOutcome::Unavailable {
            reason: ExternalUnavailableReason::NotFound
        }
    );
    assert_eq!(fake.count(), 2);
}

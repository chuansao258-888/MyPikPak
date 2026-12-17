#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::{Fake, drive, resp, share_list_body, share_row};
use mypikpak_core::share::ShareRemote;
use mypikpak_domain::{
    drive::{EntryId, MutationOutcome},
    error::DomainError,
    session::AccountScope,
    share::{ShareExpiration, ShareId, SharePresetDays},
};
use mypikpak_provider_pikpak::TransportError;
use serde_json::json;

fn scope() -> AccountScope {
    "acct".into()
}

#[tokio::test]
async fn share_secrets_never_in_debug_or_errors() {
    const URL: &str = "https://mypikpak.com/s/URL-SENTINEL";
    const PASSCODE: &str = "PASSCODE-SENTINEL";
    const TOKEN: &str = "TOKEN-SENTINEL";
    let guard = |label: &str, text: String| {
        for sentinel in [URL, PASSCODE, TOKEN, "https://mypikpak.com/s/"] {
            assert!(!text.contains(sentinel), "{label} leaks {sentinel}");
        }
    };

    // Created share: url + generated passcode in the returned DTO Debug.
    let fake = Fake::ok(vec![resp(
        200,
        json!({"share_id":"SH1","share_url":URL,"pass_code":PASSCODE}),
    )]);
    let (d, _delays) = drive(fake.clone());
    let created = d
        .create(
            &scope(),
            &[EntryId("f1".into())],
            &ShareExpiration::Preset {
                days: SharePresetDays::Seven,
            },
            true,
        )
        .await
        .unwrap();
    guard("CreatedShare", format!("{created:?}"));

    // Failure answers keep only stable codes, never the body text.
    let rejected = Fake::ok(vec![resp(
        200,
        json!({"share_url":URL,"share_error_files":[{"file_id":"f1","reason":PASSCODE}]}),
    )]);
    let (d, _delays) = drive(rejected.clone());
    let error = d
        .create(
            &scope(),
            &[EntryId("f1".into())],
            &ShareExpiration::Forever,
            false,
        )
        .await
        .expect_err("definite");
    guard("create definite error", format!("{error:?}"));

    // Detail (get) rows carry url + pass_code.
    let mut row = share_row("SH2");
    row["share_url"] = json!(URL);
    row["pass_code"] = json!(PASSCODE);
    let listed = Fake::ok(vec![share_list_body(vec![row], "")]);
    let (d, _delays) = drive(listed.clone());
    let detail = d.get(&scope(), &ShareId("SH2".into())).await.unwrap();
    guard("ShareDetail", format!("{detail:?}"));

    // Wire DTOs themselves.
    let opened = mypikpak_provider_pikpak::wire::share::decode_share_open(&json!({
        "share_status": "OK", "title": "t", "files": [],
        "next_page_token": "", "pass_code_token": TOKEN
    }))
    .unwrap();
    guard("ShareOpenWire", format!("{opened:?}"));
    let created_wire = mypikpak_provider_pikpak::wire::share::decode_share_create(&json!({
        "share_id": "SH1", "share_url": URL, "pass_code": PASSCODE
    }))
    .unwrap();
    guard("ShareCreateWire", format!("{created_wire:?}"));
    let list_wire = mypikpak_provider_pikpak::wire::share::decode_share_list(&json!({
        "data": [{ "share_id": "SH1", "share_status": "OK", "share_url": URL,
                   "pass_code": PASSCODE, "title": PASSCODE }],
        "next_page_token": TOKEN
    }))
    .unwrap();
    guard("ShareListWire row", format!("{:?}", list_wire.data));
}

fn write_count(fake: &Fake, path: &str) -> usize {
    fake.requests()
        .iter()
        .filter(|request| request.path == path)
        .count()
}

#[tokio::test]
async fn writes_never_send_twice_for_shares() {
    // PV-09/PV-17: every share write is sent exactly once, whether the
    // answer is an ambiguous status or a transport failure.
    for failure in [
        Err(TransportError),
        Ok(resp(408, json!({"error":"timeout"}))),
        Ok(resp(500, json!({"error":"internal"}))),
        Ok(resp(503, json!({"error":"unavailable"}))),
    ] {
        let label = match &failure {
            Err(_) => "transport".to_owned(),
            Ok(response) => format!("http {}", response.status),
        };

        let fake = Fake::make(vec![failure.clone()]);
        let (d, _delays) = drive(fake.clone());
        let error = d
            .create(
                &scope(),
                &[EntryId("f1".into())],
                &ShareExpiration::Forever,
                false,
            )
            .await
            .expect_err(&format!("create must be ambiguous on {label}"));
        assert_eq!(error, DomainError::MutationUnknown, "create {label}");
        assert_eq!(fake.count(), 1, "create {label} sent once");

        let fake = Fake::make(vec![
            // PV3-04: the update flow reads the row before the PATCH; only
            // the PATCH itself is the write under test.
            Ok(share_list_body(vec![share_row("SH1")], "")),
            failure.clone(),
        ]);
        let (d, _delays) = drive(fake.clone());
        let error = d
            .update(
                &scope(),
                &ShareId("SH1".into()),
                &ShareExpiration::Preset {
                    days: SharePresetDays::Seven,
                },
            )
            .await
            .expect_err(&format!("update must be ambiguous on {label}"));
        assert_eq!(error, DomainError::MutationUnknown, "update {label}");
        assert_eq!(
            fake.requests()
                .iter()
                .filter(|request| request.method == "PATCH")
                .count(),
            1,
            "update {label} sent once"
        );

        let fake = Fake::make(vec![failure.clone()]);
        let (d, _delays) = drive(fake.clone());
        let results = d
            .revoke(&scope(), &[ShareId("SH1".into()), ShareId("SH2".into())])
            .await
            .unwrap_or_else(|error| panic!("revoke settles items on {label}: {error:?}"));
        assert!(
            results
                .iter()
                .all(|item| item.outcome == MutationOutcome::Unknown)
        );
        assert_eq!(fake.count(), 1, "revoke {label} sent once");

        let fake = Fake::make(vec![
            Ok(resp(
                200,
                json!({"share_status":"OK","files":[{"id":"f1","name":"n","kind":"drive#file"}],
                       "next_page_token":"", "pass_code_token":"PT"}),
            )),
            failure.clone(),
        ]);
        let (d, _delays) = drive(fake.clone());
        let error = d
            .save(
                &scope(),
                "SHAREID1234SHAREID1234",
                None,
                &["f1".to_owned()],
                None,
            )
            .await
            .expect_err(&format!("save must be ambiguous on {label}"));
        assert_eq!(error, DomainError::MutationUnknown, "save {label}");
        assert_eq!(
            write_count(&fake, "/drive/v1/share/restore"),
            1,
            "restore {label} sent once"
        );
    }
}

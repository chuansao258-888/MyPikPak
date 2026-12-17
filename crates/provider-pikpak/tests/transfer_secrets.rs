#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod tcommon;

use common::{Fake, clocked, resp, timed};
use mypikpak_core::transfers::ports::{
    Clock as CoreClock, TransferRemote, UploadPart, UploadRemote, UploadTarget, UploadWrite,
};
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    transfers::{DownloadSourceToken, OperationId},
};
use mypikpak_provider_pikpak::{PikPakDownload, PikPakUpload, wire};
use serde_json::json;
use std::sync::Arc;
use tcommon::harness::bytes;
use tcommon::{
    ContentFake, FixedClock, ObjectFake, content_status, counter_handles, drv04_file,
    probe_resumable_body,
};

const MARKERS: [&str; 7] = [
    "OCTET-SECRET",
    "WEB-SIG",
    "MEDIA-SECRET",
    "AKID-SECRET",
    "SEC-KEY-SECRET",
    "STS-TOKEN-SECRET",
    "OBJECT-KEY-SECRET",
];

#[test]
fn resumable_probe_accepts_cname_flags_as_strings_or_booleans() {
    for (value, expected) in [
        (json!("true"), "true"),
        (json!(true), "true"),
        (json!(false), "false"),
        (json!(""), ""),
    ] {
        let mut body = probe_resumable_body("task-1");
        body["resumable"]["params"]["cname"] = value;
        let wire::resumable::ProbeWire::Resumable { credentials, .. } =
            wire::resumable::parse_probe(&body).expect("valid resumable response")
        else {
            panic!("expected resumable credentials");
        };
        assert_eq!(credentials.cname, expected);
    }
}

fn assert_clean(label: &str, rendered: &str) {
    for marker in MARKERS {
        assert!(!rendered.contains(marker), "{label} leaks {marker:?}");
    }
}

fn account() -> String {
    "acct".to_owned()
}

#[tokio::test]
async fn secrets_never_in_debug_errors_or_checkpoints() {
    // PV-12/PV-19/PV-23/PV-24: links, tokens, STS fields and object keys
    // stay inside the adapter memory; nothing crosses into Debug output,
    // errors or the checkpoint handle.

    // --- download side -------------------------------------------------
    let api = Fake::ok(vec![
        resp(200, drv04_file(|_| {})),
        resp(200, drv04_file(|_| {})),
    ]);
    let content_fake = ContentFake::scripts(vec![content_status(410)]);
    let (handles, _counter) = counter_handles();
    let (_delays, sleeper) = clocked();
    let clock: Arc<dyn CoreClock> = Arc::new(FixedClock::new(1_000_000));
    let dl =
        PikPakDownload::with_sleeper(api.clone(), Arc::new(content_fake), clock, handles, sleeper);
    let source = timed(dl.resolve_source(&account(), &EntryId("f-1".to_owned())))
        .await
        .unwrap();
    let token = source.token.clone().unwrap();
    assert_clean("DownloadSource debug", &format!("{source:?}"));
    assert_clean("token debug", &format!("{token:?}"));
    assert_clean("handle value", &token.0);
    assert!(
        !token.0.contains("cdn.example"),
        "the handle is not the link"
    );
    // The expired-link error is a stable enum: no link text anywhere.
    let error = match timed(dl.open_stream(&account(), &token, 0, 1024)).await {
        Ok(_) => panic!("410 must fail the open"),
        Err(error) => error,
    };
    assert_eq!(error, DomainError::TransferSourceExpired);
    assert_clean("open_stream error", &format!("{error:?}"));

    // A server error body carrying text still only yields the stable
    // code, and `WireError` prints its description redacted.
    let bad = Fake::make(vec![Ok(resp(
        403,
        json!({"error": "unauthenticated", "error_description": "OCTET-SECRET leaked here"}),
    ))]);
    let (handles, _counter) = counter_handles();
    let (_delays, sleeper) = clocked();
    let clock: Arc<dyn CoreClock> = Arc::new(FixedClock::new(1));
    let dl_bad = PikPakDownload::with_sleeper(
        bad,
        Arc::new(ContentFake::make(vec![])),
        clock,
        handles,
        sleeper,
    );
    let error = timed(dl_bad.resolve_source(&account(), &EntryId("f-1".to_owned())))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::AuthExpired);
    assert_clean("resolve error debug", &format!("{error:?}"));
    let wire_error = wire::error::parse(403, &json!({"error_description": "OCTET-SECRET"}));
    assert_clean("WireError debug", &format!("{wire_error:?}"));

    // --- upload side ----------------------------------------------------
    let api = Fake::ok(vec![resp(200, probe_resumable_body("task-1"))]);
    let (handles, _counter) = counter_handles();
    let (_delays, sleeper) = clocked();
    let up = PikPakUpload::with_sleeper(api.clone(), Arc::new(ObjectFake::new()), handles, sleeper);
    let operation = OperationId("op-1".to_owned());
    let target = UploadTarget {
        folder: None,
        folder_group: "group-1".to_owned(),
        relative_dir: String::new(),
        name: "a.bin".to_owned(),
    };
    let size = 10 * 1024 * 1024;
    let write = UploadWrite {
        operation: &operation,
        target: &target,
        size,
        hash: "hash-1",
    };
    let plan = timed(up.probe_instant(&account(), &write)).await.unwrap();
    assert!(matches!(
        plan,
        mypikpak_core::transfers::ports::UploadPlan::Parts { .. }
    ));
    let (session, _, _) = timed(up.upload_part(
        &account(),
        &write,
        UploadPart {
            offset: 0,
            bytes: bytes(4 * 1024 * 1024).into(),
            session: None,
            last: false,
            part_number: None,
        },
    ))
    .await
    .unwrap();
    // The checkpoint value handed to core is the random handle only.
    assert_clean("checkpoint session", &session);
    assert!(
        !session.contains("upload-id"),
        "PV-24: no uploadId in the checkpoint"
    );
    assert_clean("probe request debug", &format!("{:?}", api.requests()[0]));
    let probe_wire = wire::resumable::parse_probe(&probe_resumable_body("task-1")).unwrap();
    assert_clean("ProbeWire debug", &format!("{probe_wire:?}"));
    match probe_wire {
        wire::ProbeWire::Resumable { credentials, .. } => {
            assert_clean("ObjectCredentials debug", &format!("{credentials:?}"));
        }
        wire::ProbeWire::Instant { .. } => panic!("fixture is resumable"),
    }
    let ghost = DownloadSourceToken("ghost".to_owned());
    assert_clean("ghost token", &format!("{ghost:?}"));
}

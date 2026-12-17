#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-U07: one redacted `[upload]` line per upload stage — codes and
//! durations only, never keys, tokens, names, paths or ids.

mod common;
mod tcommon;

use mypikpak_domain::error::DomainError;
use mypikpak_provider_pikpak::api_diag;
use tcommon::{entry_body, harness, probe, probe_resumable_body, target, upload_task_body};

fn upload_lines() -> Vec<String> {
    api_diag::drain()
        .into_iter()
        .filter(|line| line.starts_with("[upload] stage="))
        .collect()
}

#[tokio::test]
async fn upl_i09_upload_diag_lines_are_redacted() {
    // A full small-file upload records probe/put/poll/receipt lines, and an
    // object error line, without leaking a single value from the bodies.
    let _serial = ring_lock().await;
    let _ = api_diag::drain();
    let h = harness(vec![
        probe_resumable_body("task-1"),
        upload_task_body("PHASE_TYPE_RUNNING", ""),
        upload_task_body("PHASE_TYPE_COMPLETE", "f-9"),
        entry_body("f-9", "报告 final.bin"),
    ]);
    let tgt = target("");
    probe(&h, "op-1", &tgt, 3).await.unwrap();
    let receipt = tcommon::harness::whole(&h, "op-1", &tgt, 3, tcommon::harness::bytes(3))
        .await
        .unwrap();
    assert_eq!(receipt.final_name, "报告 final.bin");
    let lines = upload_lines();
    let joined = lines.join("\n");
    for stage in ["stage=probe", "stage=put", "stage=poll", "stage=receipt"] {
        assert!(joined.contains(stage), "missing {stage} in:\n{joined}");
    }
    for line in &lines {
        let rest = line.strip_prefix("[upload] stage=").expect("prefix");
        for field in ["status=", "attempt=", "elapsed_ms=", "outcome="] {
            assert!(rest.contains(field), "missing {field}: {line}");
        }
        // Redaction: nothing below may ever appear in an upload line.
        for secret in [
            "AKID",
            "SEC-KEY",
            "STS",
            "token",
            "Token",
            "TOKEN",
            "bucket-1",
            "upload_tmp",
            "OBJECT-KEY",
            "a.bin",
            "报告",
            "final",
            "op-1",
            "task-1",
            "entry-1",
            "f-9",
            "hash-1",
            "group-1",
            "oss-cn",
            "mypikpak",
            "http",
            "?",
            "Bearer",
        ] {
            assert!(!line.contains(secret), "leaked {secret:?} in: {line}");
        }
    }
}

async fn ring_lock() -> tokio::sync::MutexGuard<'static, ()> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    LOCK.lock().await
}

#[tokio::test]
async fn upload_probe_failure_logs_http_and_server_code() {
    // LIB-R1-3: a non-2xx probe names the HTTP status and PikPak's own `error`
    // code on the `[upload]` line, so `invalid_input` from a write says why.
    let _serial = ring_lock().await;
    let _ = api_diag::drain();
    let api = common::Fake::make(vec![Ok(common::resp(
        400,
        serde_json::json!({
            "error": "file_name_invalid",
            "error_description": "the name secret-file-name is invalid",
        }),
    ))]);
    let h = tcommon::harness_with_api(api, tcommon::ObjectFake::new());
    let error = tcommon::plan_err(probe(&h, "op-1", &target(""), 100).await);
    assert_eq!(error, DomainError::InvalidInput);

    let lines = upload_lines();
    let line = lines
        .iter()
        .find(|line| line.contains("stage=probe"))
        .unwrap_or_else(|| panic!("no probe diag line: {lines:?}"));
    assert!(line.contains("http=400"), "{line}");
    assert!(line.contains("server_code=file_name_invalid"), "{line}");
    // SEC-01: neither the file name nor the server description leaks.
    assert!(!line.contains("a.bin"), "{line}");
    assert!(!line.contains("secret-file-name"), "{line}");
    assert!(!line.contains("description"), "{line}");
}

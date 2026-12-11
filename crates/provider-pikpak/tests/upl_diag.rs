//! TRF-U07: one redacted `[upload]` line per upload stage — codes and
//! durations only, never keys, tokens, names, paths or ids.

mod common;
mod tcommon;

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

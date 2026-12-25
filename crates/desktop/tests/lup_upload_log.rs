#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::fs;

use mypikpak_desktop::platform::diag::{
    DiagEvent, ExportMeta, LogLevel, init_file_logger, log_event, log_upload_event, logs_dir,
    set_debug_enabled, write_export_bundle,
};

fn meta() -> ExportMeta {
    ExportMeta {
        app_version: "0.12.0-beta.9".to_owned(),
        build_channel: "dev".to_owned(),
        os_version: "Windows 10.0.26100".to_owned(),
        debug_enabled: false,
        export_time_utc: "2026-12-26T00:00:00.000Z".to_owned(),
        log_dir_label: "logs".to_owned(),
    }
}

#[test]
fn lup_b06_uploads_log_export_includes_backups_and_redacts_canaries() {
    let root = tempfile::tempdir().unwrap();
    let logs = root.path().join("logs");
    let destination = root.path().join("desktop");
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("mypikpak.log"), "main log line\n").unwrap();
    fs::write(
        logs.join("uploads.log"),
        "2026-12-26T00:00:00.000Z [INFO] [upload] op=upload.summary code=ok token=CANARY-UPL-TOK path=C:\\Users\\canaryuser\\a.jpg\n",
    )
    .unwrap();
    fs::write(logs.join("uploads.log.1"), "backup one\n").unwrap();
    fs::write(logs.join("uploads.log.2"), "backup two\n").unwrap();
    fs::write(logs.join("uploads.log.3"), "should not copy\n").unwrap();

    let folder = write_export_bundle(&logs, &destination, "20261226-000100", &meta()).unwrap();
    assert!(folder.join("mypikpak.log").exists());
    assert!(folder.join("uploads.log").exists());
    assert!(folder.join("uploads.log.1").exists());
    assert!(folder.join("uploads.log.2").exists());
    assert!(!folder.join("uploads.log.3").exists());

    let exported = fs::read_to_string(folder.join("uploads.log")).unwrap();
    assert!(!exported.contains("CANARY-UPL-TOK"), "{exported}");
    assert!(!exported.contains("canaryuser"), "{exported}");
    assert!(exported.contains("token=[REDACTED]"), "{exported}");
    assert!(exported.contains("%USERPROFILE%\\a.jpg"), "{exported}");
}

#[test]
fn lup_b07_upload_log_writes_info_and_warn_with_debug_off_and_redacts() {
    let root = tempfile::tempdir().unwrap();
    init_file_logger(root.path());
    let dir = logs_dir().expect("logger initialized");
    set_debug_enabled(false);

    // Per-file DEBUG stays suppressed while detailed logging is off.
    log_event(
        LogLevel::Debug,
        "api",
        &DiagEvent {
            op: "api.ring",
            code: "line",
            elapsed_ms: None,
            fields: &[(
                "line",
                "[upload] stage=probe status=200 attempt=1 elapsed_ms=10 outcome=ok",
            )],
        },
    );

    // Summary, quota, admission (INFO) and refusal (WARN) always write to uploads.log.
    log_upload_event(
        LogLevel::Info,
        "upload",
        &DiagEvent {
            op: "upload.admission",
            code: "ok",
            elapsed_ms: None,
            fields: &[
                ("folders", "3"),
                ("files", "240"),
                ("bytes", "124800000"),
                ("scan_ms", "18"),
                ("db_ms", "12"),
                ("engine_ms", "4"),
            ],
        },
    );
    log_upload_event(
        LogLevel::Info,
        "upload",
        &DiagEvent {
            op: "upload.quota",
            code: "ok",
            elapsed_ms: None,
            fields: &[(
                "headers",
                "ratelimit-quota-day-upload=1000 min_rest=999 token=CANARY-QUOTA-TOK",
            )],
        },
    );
    log_upload_event(
        LogLevel::Warn,
        "upload",
        &DiagEvent {
            op: "upload.refusal",
            code: "429",
            elapsed_ms: None,
            fields: &[
                ("stage", "probe"),
                ("status", "429"),
                ("server_code", "rate_limited"),
                ("retry_after", "5"),
                ("active", "3"),
                ("queued", "237"),
            ],
        },
    );
    log_upload_event(
        LogLevel::Info,
        "upload",
        &DiagEvent {
            op: "upload.summary",
            code: "final",
            elapsed_ms: None,
            fields: &[
                ("seconds", "60"),
                ("queued", "0"),
                ("active", "0"),
                ("done", "240"),
                ("failed", "0"),
                ("bytes", "124800000"),
                ("files_per_min", "240.0"),
                ("refusals", "1"),
                ("retries", "1"),
                ("wait_s", "5.0"),
            ],
        },
    );

    let uploads = fs::read_to_string(dir.join("uploads.log")).expect("uploads.log written");
    assert!(
        uploads.contains("[INFO] [upload] op=upload.admission code=ok "),
        "{uploads}"
    );
    assert!(
        uploads.contains("[INFO] [upload] op=upload.quota code=ok "),
        "{uploads}"
    );
    assert!(
        uploads.contains("[WARN] [upload] op=upload.refusal code=429 "),
        "{uploads}"
    );
    assert!(
        uploads.contains("[INFO] [upload] op=upload.summary code=final "),
        "{uploads}"
    );
    assert!(!uploads.contains("CANARY-QUOTA-TOK"), "{uploads}");
    assert!(uploads.contains("token=[REDACTED]"), "{uploads}");

    let main_log = fs::read_to_string(dir.join("mypikpak.log")).expect("mypikpak.log exists");
    assert!(
        !main_log.contains("[upload] stage=probe"),
        "DEBUG per-file line must not be written while debug logging is off: {main_log}"
    );
    assert!(
        !main_log.contains("op=upload.summary"),
        "upload summaries belong in uploads.log only: {main_log}"
    );
}

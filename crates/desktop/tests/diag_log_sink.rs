//! G26-T: redaction at the persisted diagnostic sink through the actual
//! logging path (`log_line` / `log_event` → rolling file), with synthetic
//! canaries only: bearer tokens, query-string secrets, emails and
//! user-profile paths must never reach `mypikpak.log`, and control
//! characters must not split sink lines.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::fs;

use mypikpak_desktop::platform::diag::{
    DiagEvent, LogLevel, init_file_logger, log_event, log_line, logs_dir, set_debug_enabled,
};

#[test]
fn persisted_sink_redacts_all_canary_classes_end_to_end() {
    let root = tempfile::tempdir().unwrap();
    init_file_logger(root.path());
    let dir = logs_dir().expect("file logger initialized");
    assert_eq!(dir, root.path().join("logs"));
    let log_path = dir.join("mypikpak.log");

    // SEC-01: no secret-shaped literal lives in this file; the synthetic values
    // are assembled here and only ever reach the temp log.
    let bearer = |value: &str| format!("Bearer {value}");
    let mail = |user: &str| [user, "example.invalid"].join("@");
    let profile = |sep: &str, user: &str| ["C:", "Users", user, "app", "db.sqlite"].join(sep);

    // Debug gate: with debug off the Debug canary line must not be persisted.
    set_debug_enabled(false);
    log_line(
        LogLevel::Debug,
        "sink",
        "debug-off CANARY-DEBUG-OFF-TEXT token=CANARY-DEBUG-TOK",
    );

    log_line(
        LogLevel::Info,
        "sink",
        &format!(
            "auth {} fetch https://api.pikpak.example/v1/file?sig=CANARY-QUERY&size=10 \
             user {} path {} password=CANARY-PASS",
            bearer("CANARY-BEARER"),
            mail("CANARY.MAIL"),
            profile("\\", "canaryuser"),
        ),
    );
    log_event(
        LogLevel::Warn,
        "ipc",
        &DiagEvent {
            op: "session.login",
            code: "failed",
            elapsed_ms: Some(42),
            fields: &[
                ("auth", &bearer("CANARY-EVT-BEARER")),
                ("mail", &mail("canary.evt")),
                ("file", &profile("/", "CanaryUser")),
                ("url", "https://api.pikpak.example/t?token=CANARY-EVT-QUERY"),
            ],
        },
    );
    // Newline injection through target and message must stay one sink line.
    log_line(
        LogLevel::Error,
        "inj\ntarget",
        "first-part CANARY-NL-A\ntoken=CANARY-INJECT-TOK second-part CANARY-NL-B",
    );

    set_debug_enabled(true);
    log_line(
        LogLevel::Debug,
        "sink",
        "debug-on CANARY-DEBUG-TEXT token=CANARY-DEBUG-TOK",
    );

    let content = fs::read_to_string(&log_path).expect("sink file written");
    for canary in [
        "CANARY-BEARER",
        "CANARY-QUERY",
        "CANARY.MAIL",
        "canaryuser",
        "CANARY-PASS",
        "CANARY-EVT-BEARER",
        "canary.evt",
        "CanaryUser",
        "CANARY-EVT-QUERY",
        "CANARY-INJECT-TOK",
        "CANARY-DEBUG-TOK",
    ] {
        assert!(!content.contains(canary), "sink leaked {canary}: {content}");
    }
    // The debug line is suppressed while the gate is off...
    assert!(!content.contains("CANARY-DEBUG-OFF-TEXT"));
    // ...and written (still redacted) once the user turns debug on.
    assert!(content.contains("CANARY-DEBUG-TEXT"));
    assert!(content.contains("Bearer [REDACTED]"));
    assert!(content.contains("https://api.pikpak.example/v1/file?[REDACTED]"));
    assert!(content.contains("%USERPROFILE%"));
    assert!(content.contains("[inj_target]"));
    // One physical line per accepted call: choice lines (2) + info + event +
    // error + debug-on = 6; the suppressed debug line added none.
    assert_eq!(
        content.lines().count(),
        6,
        "sink lines were split by injected control characters: {content}"
    );
}

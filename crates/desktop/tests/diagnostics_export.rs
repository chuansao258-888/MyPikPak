#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::fs;

use mypikpak_desktop::platform::diag::{
    ExportMeta, export_bundle_to, init_file_logger, resolve_debug_enabled, set_debug_enabled,
    write_export_bundle, write_export_bundle_with,
};
use mypikpak_domain::error::DomainError;

fn meta() -> ExportMeta {
    ExportMeta {
        app_version: "0.11.0-beta.3".to_owned(),
        build_channel: "dev".to_owned(),
        os_version: "Windows 10.0.26100".to_owned(),
        debug_enabled: true,
        export_time_utc: "2026-12-16T04:05:06.007Z".to_owned(),
        log_dir_label: "logs".to_owned(),
    }
}

#[test]
fn diag_export_copies_all_logs_and_about() {
    let root = tempfile::tempdir().unwrap();
    let logs = root.path().join("logs");
    let destination = root.path().join("desktop");
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("mypikpak.log"), "current line\n").unwrap();
    fs::write(logs.join("mypikpak.log.1"), "backup one\n").unwrap();
    fs::write(logs.join("mypikpak.log.4"), "backup four\n").unwrap();
    fs::write(logs.join("unrelated.txt"), "do not copy\n").unwrap();

    let folder = write_export_bundle(&logs, &destination, "20261216-120000", &meta()).unwrap();
    assert_eq!(
        folder.file_name().unwrap().to_string_lossy(),
        "MyPikPak-诊断-20261216-120000"
    );
    assert_eq!(
        fs::read_to_string(folder.join("mypikpak.log")).unwrap(),
        "current line\n"
    );
    assert_eq!(
        fs::read_to_string(folder.join("mypikpak.log.1")).unwrap(),
        "backup one\n"
    );
    assert_eq!(
        fs::read_to_string(folder.join("mypikpak.log.4")).unwrap(),
        "backup four\n"
    );
    assert!(!folder.join("unrelated.txt").exists());
    let about = fs::read_to_string(folder.join("about.txt")).unwrap();
    assert!(about.contains("app_version=0.11.0-beta.3\n"));
    assert!(about.contains("build_channel=dev\n"));
    assert!(about.contains("os_version=Windows 10.0.26100\n"));
    assert!(about.contains("debug_enabled=true\n"));
    assert!(about.contains("export_time_utc=2026-12-16T04:05:06.007Z\n"));
    assert!(about.contains("log_dir=logs\n"));
}

#[test]
fn diag_export_skips_non_rotation_files() {
    let root = tempfile::tempdir().unwrap();
    let logs = root.path().join("logs");
    let destination = root.path().join("desktop");
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("mypikpak.log"), "current line\n").unwrap();
    fs::write(logs.join("mypikpak.log.4"), "backup four\n").unwrap();
    fs::write(logs.join("mypikpak.log.5"), "backup five\n").unwrap();
    fs::write(logs.join("mypikpak.log.old"), "old backup\n").unwrap();
    fs::write(logs.join("mypikpak.log.evil"), "not a rotation\n").unwrap();

    let folder = write_export_bundle(&logs, &destination, "20261216-120010", &meta()).unwrap();
    assert!(folder.join("mypikpak.log").exists());
    assert!(folder.join("mypikpak.log.4").exists());
    assert!(!folder.join("mypikpak.log.5").exists());
    assert!(!folder.join("mypikpak.log.old").exists());
    assert!(!folder.join("mypikpak.log.evil").exists());
}

#[test]
fn diag_export_redacts_tokens() {
    let root = tempfile::tempdir().unwrap();
    let logs = root.path().join("logs");
    let destination = root.path().join("desktop");
    fs::create_dir_all(&logs).unwrap();
    fs::write(
        logs.join("mypikpak.log"),
        concat!(
            "2026-12-16T00:00:00.000Z [INFO] [api] captcha_token=captcha-secret\n",
            "2026-12-16T00:00:01.000Z [INFO] [api] Authorization: Bearer bearer-secret\n",
            "2026-12-16T00:00:02.000Z [INFO] [api] password=hunter2 token=plain-secret\n",
            "2026-12-16T00:00:03.000Z [INFO] [api] fetch https://cdn.example.com/a?sig=query-secret\n",
        ),
    )
    .unwrap();

    let folder = write_export_bundle(&logs, &destination, "20261216-120001", &meta()).unwrap();
    let exported = fs::read_to_string(folder.join("mypikpak.log")).unwrap();
    for secret in [
        "captcha-secret",
        "bearer-secret",
        "hunter2",
        "plain-secret",
        "query-secret",
    ] {
        assert!(!exported.contains(secret), "leaked {secret}: {exported}");
    }
    assert!(exported.contains("captcha_token=[REDACTED]"));
    assert!(exported.contains("password=[REDACTED]"));
    assert!(exported.contains("https://cdn.example.com/a?[REDACTED]"));
}

#[test]
fn diag_export_redacts_account_data_and_paths() {
    let root = tempfile::tempdir().unwrap();
    let logs = root.path().join("logs");
    let destination = root.path().join("desktop");
    fs::create_dir_all(&logs).unwrap();
    fs::write(
        logs.join("mypikpak.log"),
        concat!(
            "2026-12-16T00:00:00.000Z [INFO] [api] account=user@example.com account_id=acct-9988 user_id=u-12345 email=person@example.org phone=+15551234\n",
            "2026-12-16T00:00:01.000Z [INFO] [api] Cookie: session=cookie-secret; theme=dark\n",
            "2026-12-16T00:00:02.000Z [INFO] [api] Set-Cookie: sid=set-cookie-secret\n",
            "2026-12-16T00:00:03.000Z [INFO] [api] Authorization: Bearer bearer-secret\n",
            "2026-12-16T00:00:04.000Z [INFO] [api] token: colon-token-secret\n",
            "2026-12-16T00:00:05.000Z [ERROR] [panic] location=C:\\Users\\tester\\AppData\\Local\\app\\src\\main.rs:1:2 payload=boom\n",
        ),
    )
    .unwrap();

    let folder = write_export_bundle(&logs, &destination, "20261216-120003", &meta()).unwrap();
    let exported = fs::read_to_string(folder.join("mypikpak.log")).unwrap();
    for secret in [
        "user@example.com",
        "person@example.org",
        "acct-9988",
        "u-12345",
        "+15551234",
        "cookie-secret",
        "set-cookie-secret",
        "bearer-secret",
        "colon-token-secret",
        "C:\\Users\\tester",
        "Users\\tester",
    ] {
        assert!(!exported.contains(secret), "leaked {secret}: {exported}");
    }
    assert!(exported.contains("account=[REDACTED]"));
    assert!(exported.contains("account_id=[REDACTED]"));
    assert!(exported.contains("email=[REDACTED]"));
    assert!(exported.contains("phone=[REDACTED]"));
    assert!(exported.contains("Authorization: [REDACTED]"));
    assert!(exported.contains("Cookie: [REDACTED]"));
    assert!(exported.contains("token: [REDACTED]"));
    assert!(exported.contains("%USERPROFILE%\\AppData\\Local\\app\\src\\main.rs:1:2"));
}

#[test]
fn diag_export_about_has_no_account_data() {
    let root = tempfile::tempdir().unwrap();
    let logs = root.path().join("logs");
    let destination = root.path().join("desktop");
    fs::create_dir_all(&logs).unwrap();
    fs::write(
        logs.join("mypikpak.log"),
        "account=user@example.com account_id=acct-9988 access_token=secret-token\n",
    )
    .unwrap();

    let folder = write_export_bundle(&logs, &destination, "20261216-120002", &meta()).unwrap();
    let about = fs::read_to_string(folder.join("about.txt")).unwrap();
    let keys: Vec<&str> = about
        .lines()
        .filter_map(|line| line.split_once('=').map(|(key, _)| key))
        .collect();
    assert_eq!(
        keys,
        [
            "app_version",
            "build_channel",
            "os_version",
            "debug_enabled",
            "export_time_utc",
            "log_dir"
        ]
    );
    for forbidden in [
        "user@example.com",
        "acct-9988",
        "secret-token",
        "account_id",
        "access_token",
        "captcha_token",
        "@",
    ] {
        assert!(
            !about.contains(forbidden),
            "about leaked {forbidden}: {about}"
        );
    }
}

#[test]
fn diag_export_about_omits_machine_paths() {
    let root = tempfile::tempdir().unwrap();
    let logs = root.path().join("logs");
    let destination = root.path().join("desktop");
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("mypikpak.log"), "line\n").unwrap();
    let mut machine_meta = meta();
    machine_meta.log_dir_label = logs.to_string_lossy().into_owned();

    let folder =
        write_export_bundle(&logs, &destination, "20261216-120020", &machine_meta).unwrap();
    let about = fs::read_to_string(folder.join("about.txt")).unwrap();
    let root_path = root.path().to_string_lossy().into_owned();
    let user_name = std::env::var("USERNAME").unwrap_or_default();

    assert!(!about.contains(":\\"), "about leaked a drive path: {about}");
    assert!(!about.contains("Users"), "about leaked Users path: {about}");
    assert!(
        !about.contains(&root_path),
        "about leaked tempdir path: {about}"
    );
    if !user_name.is_empty() {
        assert!(
            !about.contains(&user_name),
            "about leaked user name: {about}"
        );
    }
    assert!(about.contains("log_dir=logs\n"));
}

#[test]
fn export_bundle_reports_success_when_reveal_fails() {
    let root = tempfile::tempdir().unwrap();
    let logs = root.path().join("logs");
    let destination = root.path().join("desktop");
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("mypikpak.log"), "line\n").unwrap();

    let label = export_bundle_to(&logs, &destination, "20261216-120021", &meta(), |_| {
        Err(DomainError::FileFailed)
    })
    .unwrap();
    assert_eq!(label, "MyPikPak-诊断-20261216-120021");
    let folder = destination.join(&label);
    assert!(folder.join("mypikpak.log").is_file());
    assert!(folder.join("about.txt").is_file());
}

#[test]
fn diag_export_failure_leaves_no_partial_folder() {
    let root = tempfile::tempdir().unwrap();
    let logs = root.path().join("logs");
    let destination = root.path().join("desktop");
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("mypikpak.log"), "line\n").unwrap();

    let result = write_export_bundle_with(
        &logs,
        &destination,
        "20261216-120022",
        &meta(),
        |_logs, stage| {
            fs::write(stage.join("mypikpak.log"), "partial\n").unwrap();
            Err(DomainError::FileFailed)
        },
    );
    assert!(result.is_err());
    let entries: Vec<_> = fs::read_dir(&destination).unwrap().collect();
    assert!(entries.is_empty(), "left partial entries: {entries:?}");
}

#[test]
fn diag_beta_defaults_debug_on_without_choice() {
    let dir = tempfile::tempdir().unwrap();
    assert!(resolve_debug_enabled(dir.path(), "0.11.0-beta.3"));
    assert!(!resolve_debug_enabled(dir.path(), "0.11.0"));
    fs::write(dir.path().join(".debug_enabled"), b"1\n").unwrap();
    assert!(resolve_debug_enabled(dir.path(), "0.11.0"));
}

#[test]
fn diag_user_choice_overrides_beta_default() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".debug_choice"), b"1\n").unwrap();
    assert!(!resolve_debug_enabled(dir.path(), "0.11.0-beta.3"));
    fs::write(dir.path().join(".debug_enabled"), b"1\n").unwrap();
    assert!(resolve_debug_enabled(dir.path(), "0.11.0-beta.3"));

    let data_dir = tempfile::tempdir().unwrap();
    init_file_logger(data_dir.path());
    assert!(!data_dir.path().join("logs").join(".debug_choice").exists());
    set_debug_enabled(false);
    assert!(data_dir.path().join("logs").join(".debug_choice").exists());
    assert!(!data_dir.path().join("logs").join(".debug_enabled").exists());
    assert!(!resolve_debug_enabled(
        &data_dir.path().join("logs"),
        "0.11.0-beta.3"
    ));
}

/// DX-6 accepted migration: a beta without `.debug_choice` turns debug logging
/// on once; any prior choice pins the behavior across beta upgrades.
#[test]
fn diag_beta_default_applies_only_without_prior_choice() {
    let dir = tempfile::tempdir().unwrap();
    assert!(resolve_debug_enabled(dir.path(), "0.11.0-beta.4"));
    assert!(!resolve_debug_enabled(dir.path(), "0.11.0"));

    fs::write(dir.path().join(".debug_choice"), b"1\n").unwrap();
    assert!(!resolve_debug_enabled(dir.path(), "0.11.0-beta.4"));
    assert!(!resolve_debug_enabled(dir.path(), "0.11.0"));

    fs::write(dir.path().join(".debug_enabled"), b"1\n").unwrap();
    assert!(resolve_debug_enabled(dir.path(), "0.11.0-beta.4"));
}

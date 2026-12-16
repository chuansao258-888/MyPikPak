use std::fs;

use mypikpak_desktop::platform::diag::{
    ExportMeta, init_file_logger, resolve_debug_enabled, set_debug_enabled, write_export_bundle,
};

fn meta() -> ExportMeta {
    ExportMeta {
        app_version: "0.11.0-beta.3".to_owned(),
        build_channel: "dev".to_owned(),
        os_version: "Windows 10.0.26100".to_owned(),
        debug_enabled: true,
        export_time_utc: "2026-12-16T04:05:06.007Z".to_owned(),
        log_dir_label: r"C:\Users\tester\AppData\Local\com.mypikpak.dev\logs".to_owned(),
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
    fs::write(logs.join("mypikpak.log.5"), "backup five\n").unwrap();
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
        fs::read_to_string(folder.join("mypikpak.log.5")).unwrap(),
        "backup five\n"
    );
    assert!(!folder.join("unrelated.txt").exists());
    let about = fs::read_to_string(folder.join("about.txt")).unwrap();
    assert!(about.contains("app_version=0.11.0-beta.3\n"));
    assert!(about.contains("build_channel=dev\n"));
    assert!(about.contains("os_version=Windows 10.0.26100\n"));
    assert!(about.contains("debug_enabled=true\n"));
    assert!(about.contains("export_time_utc=2026-12-16T04:05:06.007Z\n"));
    assert!(about.contains("log_dir="));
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
        assert!(!about.contains(forbidden), "about leaked {forbidden}: {about}");
    }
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

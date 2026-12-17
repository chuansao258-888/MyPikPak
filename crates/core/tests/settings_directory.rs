#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod settings_common;

use std::sync::atomic::Ordering;

use mypikpak_domain::{
    error::DomainError,
    settings::{DirectoryValue, PreferenceKey, PreferenceValue, SettingsApplyStatus},
};
use settings_common::{SettingsFixture, with_timeout};

#[tokio::test]
async fn default_directory_uses_grants_only_and_never_exposes_raw_paths() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    let grant = f.grants.seed(&sid, "C:/secret/private/dir", "MyFolder");
    let res = with_timeout(f.service.update(
        &sid,
        PreferenceKey::DownloadDefaultDirectory,
        PreferenceValue::Directory(DirectoryValue {
            grant_id: Some(grant),
            label: "MyFolder".to_owned(),
        }),
    ))
    .await
    .unwrap();
    assert_eq!(res, SettingsApplyStatus::Applied);

    let snap = with_timeout(f.service.get(&sid)).await.unwrap();
    let debug_str = format!("{snap:?}");
    assert!(!debug_str.contains("C:/secret/private/dir"));
    assert_eq!(snap.summary.default_directory_label, "MyFolder");

    let bad = with_timeout(f.service.update(
        &sid,
        PreferenceKey::DownloadDefaultDirectory,
        PreferenceValue::Directory(DirectoryValue {
            grant_id: Some("nonexistent-grant".to_owned()),
            label: "Bad".to_owned(),
        }),
    ))
    .await;
    assert_eq!(bad, Err(DomainError::InvalidInput));
}

#[tokio::test]
async fn default_download_directory_uses_stored_falls_back_when_missing_and_fences_session() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    // 1. No stored directory -> system default with fell_back = false.
    let initial = with_timeout(f.service.default_download_directory(&sid))
        .await
        .unwrap();
    assert_eq!(initial.path.0, "C:/synthetic/Downloads");
    assert!(!initial.fell_back);

    // 2. Stored & usable -> returns stored path with fell_back = false.
    let grant = f.grants.seed(&sid, "D:/SavedDownloads", "SavedDownloads");
    let res = with_timeout(f.service.update(
        &sid,
        PreferenceKey::DownloadDefaultDirectory,
        PreferenceValue::Directory(DirectoryValue {
            grant_id: Some(grant),
            label: "SavedDownloads".to_owned(),
        }),
    ))
    .await
    .unwrap();
    assert_eq!(res, SettingsApplyStatus::Applied);

    let stored = with_timeout(f.service.default_download_directory(&sid))
        .await
        .unwrap();
    assert_eq!(stored.path.0, "D:/SavedDownloads");
    assert_eq!(stored.label, "SavedDownloads");
    assert!(!stored.fell_back);

    // 3. Stored directory disappears -> falls back to system default with fell_back = true.
    f.grants.usable.store(false, Ordering::Relaxed);
    let fallback = with_timeout(f.service.default_download_directory(&sid))
        .await
        .unwrap();
    assert_eq!(fallback.path.0, "C:/synthetic/Downloads");
    assert!(fallback.fell_back);

    // 4. Session change -> SessionChanged error.
    let err = with_timeout(f.service.default_download_directory("stale-session"))
        .await
        .unwrap_err();
    assert_eq!(err, DomainError::SessionChanged);
}

#[tokio::test]
async fn default_download_directory_corrupted_falls_back_and_load_error_propagates() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    // Corrupted stored download.default_directory -> system default with fell_back = true.
    f.store
        .corrupted
        .lock()
        .unwrap()
        .push(PreferenceKey::DownloadDefaultDirectory);
    let corrupted = with_timeout(f.service.default_download_directory(&sid))
        .await
        .unwrap();
    assert_eq!(corrupted.path.0, "C:/synthetic/Downloads");
    assert!(corrupted.fell_back);

    // Storage read error -> error propagates.
    f.store.fail_load.store(true, Ordering::Relaxed);
    let err = with_timeout(f.service.default_download_directory(&sid))
        .await
        .unwrap_err();
    assert_eq!(err, DomainError::StorageFailed);
}

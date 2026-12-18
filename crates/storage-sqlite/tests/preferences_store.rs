#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::Arc;

use mypikpak_core::{
    search::ports::{IndexedEntry, SearchIndexStore},
    settings::{PreferenceStore, StoredPreferenceValue},
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    search::{CoverageCompleteness, CoverageSource, SearchCoverage},
    settings::{
        CustomProxyEndpoint, PreferenceKey, PreferenceScope, ProxyConfig, ProxyMode, ProxyProtocol,
        StoredDirectory, WallpaperSelection,
    },
    transfers::PrivatePath,
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::Connection;

fn open(dir: &tempfile::TempDir) -> (std::path::PathBuf, Arc<SqliteTransferStore>) {
    let path = dir.path().join("mypikpak.sqlite3");
    let store = Arc::new(SqliteTransferStore::open(&path).expect("store opens"));
    (path, store)
}

#[test]
fn preferences_round_trip_all_value_kinds() {
    let dir = tempfile::tempdir().unwrap();
    let (_, store) = open(&dir);
    let scope = PreferenceScope::Device;

    let samples = [
        (
            PreferenceKey::DesktopLaunchAtLogin,
            StoredPreferenceValue::Bool(true),
        ),
        (
            PreferenceKey::AppearanceBlur,
            StoredPreferenceValue::Int(12),
        ),
        (
            PreferenceKey::AppearanceWallpaper,
            StoredPreferenceValue::Wallpaper(WallpaperSelection::Custom {
                token: "tok-1".to_owned(),
                display_name: "Custom".to_owned(),
            }),
        ),
        (
            PreferenceKey::NetworkProxy,
            StoredPreferenceValue::Proxy(ProxyConfig {
                mode: ProxyMode::Custom,
                custom: Some(CustomProxyEndpoint {
                    protocol: ProxyProtocol::Socks5,
                    host: "127.0.0.1".to_owned(),
                    port: 1080,
                    username: Some("user".to_owned()),
                }),
            }),
        ),
        (
            PreferenceKey::DownloadDefaultDirectory,
            StoredPreferenceValue::Directory(StoredDirectory {
                path: PrivatePath("C:/private/downloads".to_owned()),
                label: "Downloads".to_owned(),
            }),
        ),
    ];

    for (key, value) in &samples {
        store.put(&scope, *key, value, 1, 1_000).unwrap();
    }

    let loaded = store.load_all(&scope).unwrap();
    assert!(loaded.corrupted_keys.is_empty());
    for (key, value) in &samples {
        assert_eq!(loaded.entries.get(key).map(|e| &e.value), Some(value));
    }

    store.remove(&scope, PreferenceKey::AppearanceBlur).unwrap();
    let after_remove = store.load_all(&scope).unwrap();
    assert!(
        !after_remove
            .entries
            .contains_key(&PreferenceKey::AppearanceBlur)
    );
}

#[test]
fn player_volume_preference_survives_reopening_database() {
    let dir = tempfile::tempdir().unwrap();
    let (path, store) = open(&dir);
    let expected = StoredPreferenceValue::Text("61:true".to_owned());
    store
        .put(
            &PreferenceScope::Device,
            PreferenceKey::PlayerVolume,
            &expected,
            1,
            123,
        )
        .unwrap();
    drop(store);
    let reopened = SqliteTransferStore::open(&path).unwrap();
    let loaded = reopened.load_all(&PreferenceScope::Device).unwrap();
    assert_eq!(
        loaded
            .entries
            .get(&PreferenceKey::PlayerVolume)
            .map(|entry| &entry.value),
        Some(&expected)
    );
}

#[test]
fn corrupted_rows_are_reported_without_panicking_and_missing_rows_are_empty() {
    let dir = tempfile::tempdir().unwrap();
    let (path, store) = open(&dir);
    let scope = PreferenceScope::Device;

    let empty = store.load_all(&scope).unwrap();
    assert!(empty.entries.is_empty());
    assert!(empty.corrupted_keys.is_empty());

    // Inject invalid JSON and out-of-range value directly via SQLite.
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO user_preferences (scope_key, preference_key, value_json, value_version, updated_at)
         VALUES ('device', 'appearance.blur', '{not-json', 1, 100)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO user_preferences (scope_key, preference_key, value_json, value_version, updated_at)
         VALUES ('device', 'appearance.brightness', '{\"kind\":\"int\",\"value\":999}', 1, 100)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO user_preferences (scope_key, preference_key, value_json, value_version, updated_at)
         VALUES ('device', 'unknown.key', '{\"kind\":\"bool\",\"value\":true}', 1, 100)",
        [],
    )
    .unwrap();
    drop(conn);

    let loaded = store.load_all(&scope).unwrap();
    assert!(loaded.entries.is_empty());
    assert!(
        loaded
            .corrupted_keys
            .contains(&PreferenceKey::AppearanceBlur)
    );
    assert!(
        loaded
            .corrupted_keys
            .contains(&PreferenceKey::AppearanceBrightness)
    );
}

#[test]
fn clear_account_and_cache_bytes_isolate_accounts() {
    let dir = tempfile::tempdir().unwrap();
    let (_, store) = open(&dir);

    let entry = |id: &str, name: &str| IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: None,
        display_name: name.into(),
        folded_name: name.to_lowercase(),
        entry_kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes: Some(128),
        content_hash: None,
        modified_at_ms: Some(100),
        created_at_ms: Some(90),
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    };

    for (acct, id) in [("acct-a", "a1"), ("acct-b", "b1")] {
        let generation = store.begin_generation(acct, 1).unwrap();
        store
            .insert_batch(acct, generation, &[entry(id, "Report.pdf")])
            .unwrap();
        store
            .activate_generation(
                acct,
                generation,
                SearchCoverage {
                    source: CoverageSource::Local,
                    completeness: CoverageCompleteness::Complete,
                    reason: None,
                },
                1,
                1,
                2,
            )
            .unwrap();
    }

    assert!(store.cache_bytes("acct-a").unwrap() > 0);
    assert!(store.cache_bytes("acct-b").unwrap() > 0);

    store.clear_account("acct-a").unwrap();

    assert_eq!(store.cache_bytes("acct-a").unwrap(), 0);
    assert!(store.status("acct-a").unwrap().active.is_none());
    assert!(store.cache_bytes("acct-b").unwrap() > 0);
    assert!(store.status("acct-b").unwrap().active.is_some());
}

use std::path::Path;

use rusqlite::{Connection, OpenFlags, params};

use mypikpak_core::settings::{
    LoadedPreferences, PreferenceStore, StoredPreference, StoredPreferenceValue,
    registry::{decode_stored, encode_stored},
};
use mypikpak_domain::{
    error::DomainError,
    settings::{PreferenceKey, PreferenceScope},
};

use crate::store::SqliteTransferStore;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootPreferences {
    pub render_flags: (bool, bool),
    pub proxy: Option<mypikpak_domain::settings::ProxyConfig>,
}

impl Default for BootPreferences {
    fn default() -> Self {
        Self {
            render_flags: (true, false),
            proxy: None,
        }
    }
}

impl PreferenceStore for SqliteTransferStore {
    fn load_all(&self, scope: &PreferenceScope) -> Result<LoadedPreferences, DomainError> {
        let scope_key = scope.scope_key();
        self.call_read(move |conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT preference_key, value_json, value_version, updated_at
                     FROM user_preferences
                     WHERE scope_key = ?1",
                )
                .map_err(|_| crate::transfers_storage_failed())?;
            let rows = stmt
                .query_map(params![scope_key], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                })
                .map_err(|_| crate::transfers_storage_failed())?;

            let mut loaded = LoadedPreferences::default();
            for row in rows {
                let (raw_key, value_json, raw_version, updated_at_ms) =
                    row.map_err(|_| crate::transfers_storage_failed())?;
                let Some(key) = PreferenceKey::parse(&raw_key) else {
                    continue;
                };
                let Ok(version) = u32::try_from(raw_version) else {
                    loaded.corrupted_keys.push(key);
                    continue;
                };
                if version == 0 {
                    loaded.corrupted_keys.push(key);
                    continue;
                }
                match decode_stored(key, &value_json) {
                    Some(value) => {
                        loaded.entries.insert(
                            key,
                            StoredPreference {
                                value,
                                version,
                                updated_at_ms,
                            },
                        );
                    }
                    None => {
                        loaded.corrupted_keys.push(key);
                    }
                }
            }
            Ok(loaded)
        })
        .map_err(|_| DomainError::StorageFailed)
    }

    fn put(
        &self,
        scope: &PreferenceScope,
        key: PreferenceKey,
        value: &StoredPreferenceValue,
        version: u32,
        updated_at_ms: i64,
    ) -> Result<(), DomainError> {
        let scope_key = scope.scope_key();
        let pref_key = key.as_str().to_owned();
        let value_json = encode_stored(value)?;
        let version = i64::from(version.max(1));
        self.call(move |conn| {
            conn.execute(
                "INSERT INTO user_preferences (scope_key, preference_key, value_json, value_version, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(scope_key, preference_key) DO UPDATE SET
                   value_json = excluded.value_json,
                   value_version = excluded.value_version,
                   updated_at = excluded.updated_at",
                params![scope_key, pref_key, value_json, version, updated_at_ms],
            )
            .map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        })
        .map_err(|_| DomainError::StorageFailed)
    }

    fn remove(&self, scope: &PreferenceScope, key: PreferenceKey) -> Result<(), DomainError> {
        let scope_key = scope.scope_key();
        let pref_key = key.as_str().to_owned();
        self.call(move |conn| {
            conn.execute(
                "DELETE FROM user_preferences WHERE scope_key = ?1 AND preference_key = ?2",
                params![scope_key, pref_key],
            )
            .map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        })
        .map_err(|_| DomainError::StorageFailed)
    }
}

/// Reads render preferences and proxy config from one strictly read-only connection.
/// Invalid or unavailable values use the normal render defaults and system proxy.
pub fn read_boot_preferences(path: &Path) -> BootPreferences {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(conn) = Connection::open_with_flags(path, flags) else {
        return BootPreferences::default();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT preference_key, value_json
         FROM user_preferences
         WHERE scope_key = 'device'
           AND preference_key IN (
             'desktop.gpu_acceleration', 'desktop.compat_rendering', 'network.proxy'
           )",
    ) else {
        return BootPreferences::default();
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) else {
        return BootPreferences::default();
    };
    let mut preferences = BootPreferences::default();
    for row in rows.flatten() {
        let Some(key) = PreferenceKey::parse(&row.0) else {
            continue;
        };
        match (key, decode_stored(key, &row.1)) {
            (PreferenceKey::DesktopGpuAcceleration, Some(StoredPreferenceValue::Bool(value))) => {
                preferences.render_flags.0 = value;
            }
            (PreferenceKey::DesktopCompatRendering, Some(StoredPreferenceValue::Bool(value))) => {
                preferences.render_flags.1 = value;
            }
            (PreferenceKey::NetworkProxy, Some(StoredPreferenceValue::Proxy(config))) => {
                preferences.proxy = Some(config);
            }
            _ => {}
        }
    }
    preferences
}

/// Compatibility accessor for callers that need only WebView2 rendering flags.
pub fn read_boot_render_flags(path: &Path) -> (bool, bool) {
    read_boot_preferences(path).render_flags
}

/// Compatibility accessor for callers that need only the device proxy preference.
pub fn read_boot_proxy(path: &Path) -> Option<mypikpak_domain::settings::ProxyConfig> {
    read_boot_preferences(path).proxy
}

#[cfg(test)]
mod boot_proxy_tests {
    use super::*;
    use mypikpak_domain::settings::{CustomProxyEndpoint, ProxyMode, ProxyProtocol};

    #[test]
    fn px_05_read_boot_proxy_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("proxy.sqlite3");
        let store = SqliteTransferStore::open(&path).unwrap();
        let config = mypikpak_domain::settings::ProxyConfig {
            mode: ProxyMode::Custom,
            custom: Some(CustomProxyEndpoint {
                protocol: ProxyProtocol::Socks5,
                host: "127.0.0.1".into(),
                port: 1080,
                username: None,
            }),
        };
        store
            .put(
                &PreferenceScope::Device,
                PreferenceKey::NetworkProxy,
                &StoredPreferenceValue::Proxy(config.clone()),
                1,
                1,
            )
            .unwrap();
        drop(store);
        assert_eq!(read_boot_proxy(&path), Some(config));
    }

    #[test]
    fn px_10_boot_read_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("boot.sqlite3");
        let store = SqliteTransferStore::open(&path).unwrap();
        let proxy = mypikpak_domain::settings::ProxyConfig {
            mode: ProxyMode::Custom,
            custom: Some(CustomProxyEndpoint {
                protocol: ProxyProtocol::Http,
                host: "proxy.test".into(),
                port: 8080,
                username: None,
            }),
        };
        store
            .put(
                &PreferenceScope::Device,
                PreferenceKey::DesktopGpuAcceleration,
                &StoredPreferenceValue::Bool(false),
                1,
                1,
            )
            .unwrap();
        store
            .put(
                &PreferenceScope::Device,
                PreferenceKey::DesktopCompatRendering,
                &StoredPreferenceValue::Bool(true),
                1,
                2,
            )
            .unwrap();
        store
            .put(
                &PreferenceScope::Device,
                PreferenceKey::NetworkProxy,
                &StoredPreferenceValue::Proxy(proxy.clone()),
                1,
                3,
            )
            .unwrap();
        drop(store);

        assert_eq!(
            read_boot_preferences(&path),
            BootPreferences {
                render_flags: (false, true),
                proxy: Some(proxy),
            }
        );
    }
}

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

impl PreferenceStore for SqliteTransferStore {
    fn load_all(&self, scope: &PreferenceScope) -> Result<LoadedPreferences, DomainError> {
        let scope_key = scope.scope_key();
        self.call(move |conn| {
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

/// Opens the SQLite database strictly read-only to read the pre-builder
/// WebView2 rendering flags (`desktop.gpu_acceleration`, `desktop.compat_rendering`).
/// Any failure (missing file, missing table, corrupted row) falls back to `(true, false)`.
pub fn read_boot_render_flags(path: &Path) -> (bool, bool) {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(conn) = Connection::open_with_flags(path, flags) else {
        return (true, false);
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT preference_key, value_json
         FROM user_preferences
         WHERE scope_key = 'device'
           AND preference_key IN ('desktop.gpu_acceleration', 'desktop.compat_rendering')",
    ) else {
        return (true, false);
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) else {
        return (true, false);
    };
    let mut gpu_acceleration = true;
    let mut compat_rendering = false;
    for row in rows.flatten() {
        let Some(key) = PreferenceKey::parse(&row.0) else {
            continue;
        };
        if let Some(StoredPreferenceValue::Bool(value)) = decode_stored(key, &row.1) {
            match key {
                PreferenceKey::DesktopGpuAcceleration => gpu_acceleration = value,
                PreferenceKey::DesktopCompatRendering => compat_rendering = value,
                _ => {}
            }
        }
    }
    (gpu_acceleration, compat_rendering)
}

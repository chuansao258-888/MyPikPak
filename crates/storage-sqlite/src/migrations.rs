use rusqlite::Connection;

use mypikpak_core::transfers::ports::StorageError;

pub struct Migration {
    pub version: i64,
    pub sql: &'static str,
}

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: include_str!("../migrations/0001_transfers.sql"),
    },
    Migration {
        version: 2,
        sql: include_str!("../migrations/0002_upload_cloud_ledger.sql"),
    },
    Migration {
        version: 3,
        sql: include_str!("../migrations/0003_download_segments.sql"),
    },
    Migration {
        version: 4,
        sql: include_str!("../migrations/0004_search_preferences.sql"),
    },
    Migration {
        version: 5,
        sql: include_str!("../migrations/0005_play_history.sql"),
    },
    Migration {
        version: 6,
        sql: include_str!("../migrations/0006_search_resume_token.sql"),
    },
    Migration {
        version: 7,
        sql: include_str!("../migrations/0007_upload_multipart_checkpoints.sql"),
    },
    Migration {
        version: 8,
        sql: include_str!("../migrations/0008_drive_local_first.sql"),
    },
    Migration {
        version: 9,
        sql: include_str!("../migrations/0009_folder_display_modes.sql"),
    },
    Migration {
        version: 10,
        sql: include_str!("../migrations/0010_upload_create_intent.sql"),
    },
    Migration {
        version: 11,
        sql: include_str!("../migrations/0011_staging_cleanup_pending.sql"),
    },
    Migration {
        version: 12,
        sql: include_str!("../migrations/0012_preview_covering_index.sql"),
    },
    Migration {
        version: 13,
        sql: include_str!("../migrations/0013_local_pins.sql"),
    },
    Migration {
        version: 14,
        sql: include_str!("../migrations/0014_local_collections.sql"),
    },
    Migration {
        version: 15,
        sql: include_str!("../migrations/0015_facet_page_indexes.sql"),
    },
    Migration {
        version: 16,
        sql: include_str!("../migrations/0016_facet_page_snapshots.sql"),
    },
    Migration {
        version: 17,
        sql: include_str!("../migrations/0017_page_snapshots.sql"),
    },
    Migration {
        version: 18,
        sql: include_str!("../migrations/0018_image_dimensions.sql"),
    },
    Migration {
        version: 19,
        sql: include_str!("../migrations/0019_collection_sort_index.sql"),
    },
    Migration {
        version: 20,
        sql: include_str!("../migrations/0020_content_hash.sql"),
    },
    Migration {
        version: 21,
        sql: include_str!("../migrations/0021_subtitle_choice.sql"),
    },
    Migration {
        version: 22,
        sql: include_str!("../migrations/0022_work_covers.sql"),
    },
    Migration {
        version: 23,
        sql: include_str!("../migrations/0023_drop_redundant_indexes.sql"),
    },
    Migration {
        version: 24,
        sql: include_str!("../migrations/0024_thumbnail_links.sql"),
    },
    Migration {
        version: 25,
        sql: include_str!("../migrations/0025_library.sql"),
    },
    Migration {
        version: 26,
        sql: include_str!("../migrations/0026_library_backend_perf.sql"),
    },
    Migration {
        version: 27,
        sql: include_str!("../migrations/0027_library_code_kind.sql"),
    },
    Migration {
        version: 28,
        sql: include_str!("../migrations/0028_library_subtitle_jobs.sql"),
    },
    Migration {
        version: 29,
        sql: include_str!("../migrations/0029_upload_remote_cleanups.sql"),
    },
    Migration {
        version: 30,
        sql: include_str!("../migrations/0030_library_actor_photos.sql"),
    },
    Migration {
        version: 31,
        sql: include_str!("../migrations/0031_library_organize.sql"),
    },
    Migration {
        version: 32,
        sql: include_str!("../migrations/0032_upload_folder_jobs.sql"),
    },
    Migration {
        version: 33,
        sql: include_str!("../migrations/0033_library_actor_photo_state.sql"),
    },
    Migration {
        version: 34,
        sql: include_str!("../migrations/0034_library_small_indexes.sql"),
    },
    Migration {
        version: 35,
        sql: include_str!("../migrations/0035_library_visible_counts.sql"),
    },
    Migration {
        version: 36,
        sql: include_str!("../migrations/0036_library_actor_photos_again.sql"),
    },
    Migration {
        version: 37,
        sql: include_str!("../migrations/0037_local_pin_defaults.sql"),
    },
    Migration {
        version: 38,
        sql: include_str!("../migrations/0038_duplicate_keep_rules.sql"),
    },
    Migration {
        version: 39,
        sql: include_str!("../migrations/0039_subtitle_ai_runs.sql"),
    },
    Migration {
        version: 40,
        sql: include_str!("../migrations/0040_subtitle_choice_ai.sql"),
    },
    Migration {
        version: 41,
        sql: include_str!("../migrations/0041_subtitle_ai_uploaded_name.sql"),
    },
];

pub fn checksum(sql: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in sql.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Applies pending migrations in registry order. Every applied version must
/// exist in the registry with a matching checksum (unknown or edited versions
/// are an unrecoverable migration failure); unapplied ones are applied in
/// order. Matching by version, not by position, lets a lane register 0032
/// while 0031 is still on another branch: the merge inserts 31 before 32 and
/// databases that already applied 32 pick 31 up on the next start.
pub fn apply(conn: &mut Connection, migrations: &[Migration]) -> Result<(), StorageError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations(
           version INTEGER PRIMARY KEY,
           checksum TEXT NOT NULL,
           applied_at INTEGER NOT NULL
         )",
    )
    .map_err(|_| StorageError::MigrationFailed)?;

    for pair in migrations.windows(2) {
        if pair[0].version >= pair[1].version {
            return Err(StorageError::MigrationFailed);
        }
    }

    let mut statement = conn
        .prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")
        .map_err(|_| StorageError::MigrationFailed)?;
    let applied = statement
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
        .map_err(|_| StorageError::MigrationFailed)?;
    drop(statement);

    for (version, stored_checksum) in &applied {
        let Some(migration) = migrations.iter().find(|m| m.version == *version) else {
            return Err(StorageError::MigrationFailed);
        };
        if checksum(migration.sql) != *stored_checksum {
            return Err(StorageError::MigrationFailed);
        }
    }

    for migration in migrations
        .iter()
        .filter(|m| !applied.iter().any(|(version, _)| *version == m.version))
    {
        let tx = conn
            .transaction()
            .map_err(|_| StorageError::MigrationFailed)?;
        tx.execute_batch(migration.sql)
            .map_err(|_| StorageError::MigrationFailed)?;
        tx.execute(
            "INSERT INTO schema_migrations(version, checksum, applied_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                migration.version,
                checksum(migration.sql),
                crate::store::now_ms() as i64
            ],
        )
        .map_err(|_| StorageError::MigrationFailed)?;
        tx.commit().map_err(|_| StorageError::MigrationFailed)?;
    }
    Ok(())
}

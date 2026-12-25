#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_storage_sqlite::migrations::{MIGRATIONS, checksum};
use std::{
    fs,
    path::{Path, PathBuf},
};

const GOLDEN_CHECKSUMS: &[(&str, &str)] = &[
    ("0001_transfers.sql", "a29065387a977d0d"),
    ("0002_upload_cloud_ledger.sql", "9e3373bf4aa87c93"),
    ("0003_download_segments.sql", "f2e660bb8c54a7f5"),
    ("0004_search_preferences.sql", "dfd3d9fd96198d08"),
    ("0005_play_history.sql", "5cc5423006674836"),
    ("0006_search_resume_token.sql", "b45dec773645a176"),
    ("0007_upload_multipart_checkpoints.sql", "9c80bb2c3ed8692c"),
    ("0008_drive_local_first.sql", "87f9baba957484d7"),
    ("0009_folder_display_modes.sql", "576a1ff7687e148a"),
    ("0010_upload_create_intent.sql", "d072666344c25093"),
    ("0011_staging_cleanup_pending.sql", "677f5d2162dabe08"),
    ("0012_preview_covering_index.sql", "abe581933a241dfd"),
    ("0013_local_pins.sql", "41d5b52c86d366a5"),
    ("0014_local_collections.sql", "3024b2c7d065e6fa"),
    ("0015_facet_page_indexes.sql", "0311a8f1acebd5d3"),
    ("0016_facet_page_snapshots.sql", "ef697d5d81567b59"),
    ("0017_page_snapshots.sql", "69e8682d5d13d447"),
    ("0018_image_dimensions.sql", "01a0e09e61080fee"),
    ("0019_collection_sort_index.sql", "ef9639e7c64605b8"),
    ("0020_content_hash.sql", "2a1dc6b400413822"),
    ("0021_subtitle_choice.sql", "47052c35681b70e5"),
    ("0022_work_covers.sql", "9265b9857ee0c25f"),
    ("0023_drop_redundant_indexes.sql", "700291ce970aad1a"),
    ("0024_thumbnail_links.sql", "0f3d1b586174cc7f"),
    ("0025_library.sql", "deb997c0a1d728d0"),
    ("0026_library_backend_perf.sql", "98e059d720368b7b"),
    ("0027_library_code_kind.sql", "7f8ab8b4274e8bfd"),
    ("0028_library_subtitle_jobs.sql", "8389ddd7ed87a22b"),
    ("0029_upload_remote_cleanups.sql", "1721cde477b58da0"),
    ("0030_library_actor_photos.sql", "d7aa2cb7ab9f4be3"),
    ("0032_upload_folder_jobs.sql", "3b2d335445c1b0b6"),
];

/// LUP lane decision (dispatch 2026-12-26): 0031 belongs to the organizing
/// lane and is inserted before 0032 at the merge. Only this number may be
/// missing; the row is removed when 0031 lands. Any other gap still fails.
const PENDING_MERGE_GAPS: &[u32] = &[31];

fn migrations_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations")
}

fn validate(
    files: &[(String, String)],
    registry: &[(i64, String)],
    goldens: &[(&str, &str)],
) -> Result<(), String> {
    if files.len() != registry.len() {
        return Err(format!(
            "migrations directory has {} files but MIGRATIONS has {} entries",
            files.len(),
            registry.len()
        ));
    }
    if registry.len() != goldens.len() {
        return Err(format!(
            "MIGRATIONS has {} entries but golden checksums list has {} (new migrations must append a golden row, never edit existing ones)",
            registry.len(),
            goldens.len()
        ));
    }
    let mut previous_number = 0_u32;
    for (index, ((name, sql), (version, registry_sql))) in
        files.iter().zip(registry.iter()).enumerate()
    {
        let Some(number) = name
            .get(..4)
            .and_then(|prefix| prefix.parse::<u32>().ok())
            .filter(|_| name.as_bytes().get(4) == Some(&b'_') && name.ends_with(".sql"))
        else {
            return Err(format!("migration file {name:?} is not NNNN_name.sql"));
        };
        if number <= previous_number {
            return Err(format!(
                "migration file {name:?} is out of order after {previous_number:04}"
            ));
        }
        for missing in previous_number + 1..number {
            if !PENDING_MERGE_GAPS.contains(&missing) {
                return Err(format!(
                    "migration numbering gaps at {missing:04} (only the documented merge-pending numbers {PENDING_MERGE_GAPS:?} may be missing)"
                ));
            }
        }
        previous_number = number;
        if name.as_str()[5..name.len() - 4].trim().is_empty() {
            return Err(format!("migration file {name:?} has an empty name"));
        }
        if *version != number as i64 {
            return Err(format!(
                "MIGRATIONS[{index}].version is {version}, expected {number} for {name}"
            ));
        }
        if sql != registry_sql {
            return Err(format!(
                "migrations/{name} content differs from MIGRATIONS[{index}].sql (files and registry must stay append-only and identical)"
            ));
        }
        let (golden_name, golden_hash) = goldens[index];
        if golden_name != name {
            return Err(format!(
                "golden checksums row {index} is {golden_name}, expected {name}"
            ));
        }
        let actual = checksum(registry_sql);
        if actual != golden_hash {
            return Err(format!(
                "migrations/{name} checksum {actual} differs from golden {golden_hash} (existing migrations are append-only; never edit them)"
            ));
        }
    }
    Ok(())
}

#[test]
fn migrations_append_only() {
    let dir = migrations_dir();
    let mut files: Vec<(String, String)> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().to_string();
            let sql = fs::read_to_string(entry.path()).unwrap();
            (name, sql)
        })
        .filter(|(name, _)| name.ends_with(".sql"))
        .collect();
    files.sort_by(|left, right| left.0.cmp(&right.0));
    let registry: Vec<(i64, String)> = MIGRATIONS
        .iter()
        .map(|migration| (migration.version, migration.sql.to_string()))
        .collect();
    validate(&files, &registry, GOLDEN_CHECKSUMS).unwrap();
}

#[test]
fn migrations_append_only_detects_gap_and_tamper() {
    let checksum_1 = checksum("SELECT 1;");
    let checksum_3 = checksum("SELECT 3;");
    let files = vec![
        ("0001_a.sql".to_string(), "SELECT 1;".to_string()),
        ("0003_c.sql".to_string(), "SELECT 3;".to_string()),
    ];
    let registry = vec![(1, "SELECT 1;".to_string()), (3, "SELECT 3;".to_string())];
    let goldens = vec![
        ("0001_a.sql", checksum_1.as_str()),
        ("0003_c.sql", checksum_3.as_str()),
    ];
    let gap = validate(&files, &registry, &goldens);
    assert!(gap.is_err(), "non-contiguous migration numbering must fail");

    let files = vec![("0001_a.sql".to_string(), "SELECT 1;".to_string())];
    let registry = vec![(1, "SELECT 1;".to_string())];
    let goldens = vec![("0001_a.sql", "0000000000000000")];
    let tampered = validate(&files, &registry, &goldens);
    assert!(tampered.is_err(), "edited migration checksum must fail");

    let checksum_2 = checksum("SELECT 2;");
    let registry = vec![(1, "SELECT 2;".to_string())];
    let goldens = vec![("0001_a.sql", checksum_2.as_str())];
    let drift = validate(&files, &registry, &goldens);
    assert!(drift.is_err(), "file/registry drift must fail");
}

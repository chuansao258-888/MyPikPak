#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! QR-G2: cold-start writer budget on the 1 M-row fixture.
//!
//! Open, staging purge and cache-size estimate are the startup jobs. On the
//! 1 M-row index they must leave the single writer free within 50 ms in total;
//! the fixture reuses `common::search` like the other 1 M-row tests.

mod common;

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use std::time::{Duration, Instant};

use budget_support::budget;
use common::search::{A, coverage, row};
use mypikpak_core::search::ports::{IndexPatch, SearchIndexStore};
use mypikpak_core::transfers::ports::StorageError;
use mypikpak_storage_sqlite::{SqliteTransferStore, StoreLane};

const ROWS: usize = 1_000_000;
const BATCH: usize = 20_000;
const WRITER_FREE_BOUND: Duration = Duration::from_millis(50);
const SYNC_DELETES: usize = 664;
const SYNC_DELETE_BOUND: Duration = Duration::from_secs(1);

fn build_1m_index(dir: &tempfile::TempDir, path_fixture: bool) -> (SqliteTransferStore, i64) {
    let path = dir.path().join("mypikpak.sqlite3");
    let store = SqliteTransferStore::open(&path).unwrap();
    let generation = store.begin_generation(A, 1).unwrap();
    for start in (0..ROWS).step_by(BATCH) {
        let end = (start + BATCH).min(ROWS);
        let entries: Vec<_> = (start..end)
            .map(|index| {
                row(
                    &format!("m{index:07}"),
                    &format!("file 海边 {index:07}"),
                    Some(1_000_000 - index as i64),
                )
            })
            .collect();
        store.insert_batch(A, generation, &entries).unwrap();
    }
    if path_fixture {
        let mut path = Vec::new();
        for i in 0..5 {
            let mut entry = row(&format!("path-{i}"), &format!("segment-{i}"), None);
            entry.parent_id = (i > 0).then(|| format!("path-{}", i - 1));
            path.push(entry);
        }
        store.insert_batch(A, generation, &path).unwrap();
    }
    store
        .activate_generation(A, generation, coverage(true), 1, ROWS as u64, 2)
        .unwrap();
    (store, generation)
}

#[test]
#[ignore = "perf: QR-G2, builds a ~1 GB 1M-row temporary index"]
fn perf_cold_start_writer_stays_free_1m() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    {
        let (store, generation) = build_1m_index(&dir, false);
        drop(store);
        // The index refuses staging names today; only older versions left them.
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute(
                "INSERT INTO search_index_entries(account_scope, generation, entry_id,
                   display_name, folded_name, entry_kind, category, modified_at)
                 VALUES (?1, ?2, 'staging', ?3, ?3, 'file', 'doc', 1)",
                rusqlite::params![A, generation, ".movie.nfo.mpk-0123456789ab.tmp"],
            )
            .unwrap();
    }

    let started = Instant::now();
    let store = SqliteTransferStore::open(&path).unwrap();
    let purged = store.purge_internal_staging(A, 1).unwrap();
    let estimated = store.cache_bytes(A).unwrap();
    let foreground_started = Instant::now();
    store
        .dispatch(StoreLane::WriteForeground, |_| Ok::<(), StorageError>(()))
        .unwrap();
    let foreground = foreground_started.elapsed();
    let total = started.elapsed();
    let bound = budget(WRITER_FREE_BOUND);
    eprintln!(
        "perf_cold_start_writer_stays_free_1m open+purge+cache_bytes={total:?} \
         foreground={foreground:?} purged={purged} estimated={estimated} budget={bound:?}"
    );
    assert_eq!(purged, 1, "the staging row must be purged");
    assert!(estimated > 0, "cache-size estimate must be non-zero");
    assert!(
        total <= bound,
        "open, purge and cache-size estimate occupied the writer for {total:?} (budget {bound:?})"
    );
    assert!(
        foreground <= bound,
        "a foreground write waited {foreground:?} after cold-start jobs (budget {bound:?})"
    );
}

/// SC-A6: 664 synced deletes of files on the 1 M-row index must not read the
/// whole generation per delete (STU-B05 for everything waiting behind them).
#[test]
#[ignore = "perf: SC-A6, builds a ~1 GB 1M-row temporary index"]
fn perf_sync_deletes_stay_cheap_1m() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _generation) = build_1m_index(&dir, false);
    let patches: Vec<IndexPatch> = (1..=SYNC_DELETES)
        .map(|index| IndexPatch::Delete(format!("m{index:07}")))
        .collect();
    let started = Instant::now();
    let outcome = store.apply_active_patches(A, &patches, None).unwrap();
    let elapsed = started.elapsed();
    let bound = budget(SYNC_DELETE_BOUND);
    eprintln!(
        "perf_sync_deletes_stay_cheap_1m deletes={SYNC_DELETES} elapsed={elapsed:?} \
         removed={} budget={bound:?}",
        outcome.removed_rows
    );
    assert!(
        outcome.applied,
        "the active generation must accept the patches"
    );
    assert_eq!(
        outcome.removed_rows, SYNC_DELETES,
        "each deleted file removes exactly one row"
    );
    assert!(
        elapsed <= bound,
        "{SYNC_DELETES} synced deletes took {elapsed:?} (budget {bound:?})"
    );
}

#[test]
#[ignore = "perf: CLI-R9, builds a 1M-row temporary index"]
fn cli_perf_resolve_1m() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _generation) = build_1m_index(&dir, true);
    let started = Instant::now();
    let mut parent = None;
    for i in 0..5 {
        let entries = store
            .entries_named(A, parent.as_deref(), &format!("segment-{i}"))
            .unwrap();
        assert_eq!(entries.len(), 1);
        parent = Some(entries[0].entry_id.clone());
    }
    assert_eq!(parent.as_deref(), Some("path-4"));
    let elapsed = started.elapsed();
    let bound = budget(Duration::from_millis(20));
    assert!(
        elapsed <= bound,
        "five indexed lookups took {elapsed:?} (budget {bound:?})"
    );
}

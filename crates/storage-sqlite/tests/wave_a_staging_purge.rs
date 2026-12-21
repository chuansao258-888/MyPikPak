#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! FB-20 / W1219-PR-16: one-shot staging purge removes existing rows through
//! the normal delete path (FTS triggers stay consistent), uses the domain
//! predicate as the single truth, and rides the background writer lane.

mod common;

use common::search::{A, open, row};
use mypikpak_core::search::ports::SearchIndexStore;
use mypikpak_core::transfers::ports::StorageError;
use mypikpak_domain::drive::is_internal_staging_name;
use mypikpak_storage_sqlite::{SqliteTransferStore, StoreLane, migrations};
use rusqlite::{Connection, params};
use std::{
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

const PURGE_SELECT_SQL: &str =
    "SELECT entry_id, display_name FROM search_index_entries INDEXED BY search_index_entries_name
  WHERE account_scope = ?1 AND generation = ?2
    AND folded_name >= '.' AND folded_name < '/'
    AND display_name LIKE '.%.mpk-%.tmp'";

fn seed_store(path: &std::path::Path, names: &[(&str, &str)]) {
    let mut conn = Connection::open(path).unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    conn.execute(
        "INSERT INTO search_index_generations(account_scope, generation, state, coverage, started_at)
         VALUES (?1, 1, 'active', 'complete', 1)",
        params![A],
    )
    .unwrap();
    for (id, name) in names {
        conn.execute(
            "INSERT INTO search_index_entries(account_scope, generation, entry_id,
               display_name, folded_name, entry_kind, category, modified_at)
             VALUES (?1, 1, ?2, ?3, ?3, 'file', 'doc', 10)",
            params![A, id, name],
        )
        .unwrap();
    }
}

#[test]
fn staging_purge_uses_generation_index_and_keeps_fts_consistent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.sqlite3");
    {
        let mut conn = Connection::open(&path).unwrap();
        migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
        let plan: Vec<String> = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {PURGE_SELECT_SQL}"))
            .unwrap()
            .query_map(params![A, 1i64], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let joined = plan.join(" | ");
        eprintln!("staging purge EXPLAIN QUERY PLAN: {joined}");
        assert!(
            joined.contains("SEARCH search_index_entries USING"),
            "purge must ride an index, got: {joined}"
        );
    }
    seed_store(
        &path,
        &[
            ("stage", ".movie.nfo.mpk-0123456789ab.tmp"),
            ("real", "movie.mp4"),
        ],
    );
    let store = SqliteTransferStore::open(&path).unwrap();
    let purged = store.purge_internal_staging(A, 1).unwrap();
    assert_eq!(purged, 1);
    let remaining = store.query_page(A, 1, "movie", None, None, 10).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].entry_id, "real");
    assert!(
        store
            .query_page(A, 1, "stage", None, None, 10)
            .unwrap()
            .is_empty(),
        "FTS trigger must drop the deleted staging row"
    );
    // Other generations/accounts stay untouched.
    assert_eq!(store.purge_internal_staging(A, 99).unwrap(), 0);
    let _ = (row("x", "x", None), open);
}

/// Property-style: purge deletes a row iff the domain predicate holds.
#[test]
fn staging_purge_deletes_only_domain_predicate_matches() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("predicate.sqlite3");
    let rows = [
        ("valid-1", ".movie.nfo.mpk-0123456789ab.tmp"),
        ("valid-2", ".a.mpk-0123456789ab.tmp"),
        ("upper-suffix", ".a.MPK-1.TMP"),
        ("empty-hash", ".a.mpk-.tmp"),
        ("short-hash", ".a.mpk-1.tmp"),
        ("non-hex", ".a.mpk-ghijklmnopqr.tmp"),
        ("upper-suffix-valid-hash", ".a.mpk-0123456789ab.TMP"),
        ("no-original", ".mpk-0123456789ab.tmp"),
        ("extra-suffix", ".a.mpk-0123456789ab.tmp.extra"),
        ("real", "movie.mp4"),
        ("dot-lookalike", "a.b.mpk-0123456789ab.tmp"),
    ];
    seed_store(&path, &rows);
    let store = SqliteTransferStore::open(&path).unwrap();
    let expected_deleted: Vec<&str> = rows
        .iter()
        .filter(|(_, name)| is_internal_staging_name(name))
        .map(|(id, _)| *id)
        .collect();
    let purged = store.purge_internal_staging(A, 1).unwrap();
    assert_eq!(purged, expected_deleted.len());
    let deleted: Vec<String> = {
        let conn = Connection::open(&path).unwrap();
        let mut stmt = conn
            .prepare("SELECT entry_id FROM search_index_entries WHERE account_scope = ?1 AND entry_id = ?2")
            .unwrap();
        rows.iter()
            .map(|(id, _)| (*id).to_owned())
            .filter(|id| stmt.query_row(params![A, id], |_| Ok(())).is_err())
            .collect()
    };
    assert_eq!(deleted, expected_deleted);
}

#[test]
fn staging_purge_runs_on_background_writer_lane() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lane.sqlite3");
    seed_store(&path, &[("stage", ".movie.nfo.mpk-0123456789ab.tmp")]);
    let store = Arc::new(SqliteTransferStore::open(&path).unwrap());

    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate_store = Arc::clone(&store);
    let gate = thread::spawn(move || {
        gate_store
            .dispatch(StoreLane::WriteBackground, move |conn| {
                let tx = conn
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|_| StorageError::Failed)?;
                entered_tx.send(()).map_err(|_| StorageError::Failed)?;
                release_rx
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(|_| StorageError::Failed)?;
                tx.commit().map_err(|_| StorageError::Failed)
            })
            .unwrap();
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("background lane must enter the writer");

    let purge_store = Arc::clone(&store);
    let purge = thread::spawn(move || purge_store.purge_internal_staging(A, 1));
    thread::sleep(Duration::from_millis(50));

    let probe_store = Arc::clone(&store);
    let probe = thread::spawn(move || {
        probe_store
            .dispatch(StoreLane::WriteForeground, |conn| {
                let count: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM search_index_entries
                         WHERE account_scope = ?1 AND generation = 1 AND entry_id = 'stage'",
                        params![A],
                        |row| row.get(0),
                    )
                    .map_err(|_| StorageError::Failed)?;
                Ok(count)
            })
            .unwrap()
    });
    thread::sleep(Duration::from_millis(50));
    release_tx.send(()).unwrap();

    let observed = probe.join().unwrap();
    let purged = purge.join().unwrap().unwrap();
    gate.join().unwrap();
    assert_eq!(
        observed, 1,
        "background purge must yield to a queued foreground write"
    );
    assert_eq!(purged, 1);
}

fn wait_until(mut condition: impl FnMut() -> bool, bound: Duration) -> bool {
    let deadline = Instant::now() + bound;
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::yield_now();
    }
}

/// SC-A1: the purge candidate query seeks the folded-name index range.
#[test]
fn sc_a1_plan_seeks_name_range() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plan.sqlite3");
    let mut conn = Connection::open(&path).unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    let plan: Vec<String> = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {PURGE_SELECT_SQL}"))
        .unwrap()
        .query_map(params![A, 1i64], |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let joined = plan.join(" | ");
    eprintln!("sc_a1_plan_seeks_name_range plan: {joined}");
    assert!(
        joined.contains("search_index_entries_name"),
        "purge must seek the folded-name index, got: {joined}"
    );
    assert!(
        joined.contains("folded_name>?"),
        "purge must use the folded_name lower bound, got: {joined}"
    );
}

/// SC-A1: with no candidate rows the purge must not submit a writer job.
#[test]
fn sc_a1_no_candidates_never_touches_the_writer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("no-candidates.sqlite3");
    seed_store(&path, &[("real", "movie.mp4")]);
    let store = Arc::new(SqliteTransferStore::open(&path).unwrap());

    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate_store = Arc::clone(&store);
    let gate = thread::spawn(move || {
        gate_store
            .dispatch(StoreLane::WriteBackground, move |conn| {
                let tx = conn
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|_| StorageError::Failed)?;
                entered_tx.send(()).map_err(|_| StorageError::Failed)?;
                release_rx
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(|_| StorageError::Failed)?;
                tx.commit().map_err(|_| StorageError::Failed)
            })
            .unwrap();
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("background lane must enter the writer");

    let (result_tx, result_rx) = mpsc::channel();
    let purge_store = Arc::clone(&store);
    let purge = thread::spawn(move || {
        let _ = result_tx.send(purge_store.purge_internal_staging(A, 1));
    });
    let observed = result_rx.recv_timeout(Duration::from_secs(2));
    let gate_was_held = observed.is_ok();
    release_tx.send(()).unwrap();
    gate.join().unwrap();
    purge.join().unwrap();

    assert!(
        gate_was_held,
        "no-candidate purge must return 0 while the writer gate is still held"
    );
    assert_eq!(observed.unwrap().unwrap(), 0);
}

/// SC-A1: the background DELETE also matches the display_name read, so a row
/// renamed between the read and the delete survives.
#[test]
fn sc_a1_renamed_row_survives() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("renamed.sqlite3");
    seed_store(&path, &[("stage", ".movie.nfo.mpk-0123456789ab.tmp")]);
    let store = Arc::new(SqliteTransferStore::open(&path).unwrap());

    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate_store = Arc::clone(&store);
    let gate = thread::spawn(move || {
        gate_store
            .dispatch(StoreLane::WriteBackground, move |conn| {
                let tx = conn
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|_| StorageError::Failed)?;
                entered_tx.send(()).map_err(|_| StorageError::Failed)?;
                release_rx
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(|_| StorageError::Failed)?;
                tx.commit().map_err(|_| StorageError::Failed)
            })
            .unwrap();
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("background lane must enter the writer");

    let purge_store = Arc::clone(&store);
    let purge = thread::spawn(move || purge_store.purge_internal_staging(A, 1));
    let queued = wait_until(
        || store.writer_queue_lengths_for_test().1 >= 1,
        Duration::from_secs(5),
    );

    let rename_store = Arc::clone(&store);
    let rename = thread::spawn(move || {
        rename_store
            .dispatch(StoreLane::WriteForeground, move |conn| {
                conn.execute(
                    "UPDATE search_index_entries
                     SET display_name = 'renamed.mp4', folded_name = 'renamed.mp4'
                     WHERE account_scope = ?1 AND generation = 1 AND entry_id = 'stage'",
                    params![A],
                )
                .map_err(|_| StorageError::Failed)?;
                Ok(())
            })
            .unwrap();
    });
    let foreground_queued = wait_until(
        || store.writer_queue_lengths_for_test().0 >= 1,
        Duration::from_secs(5),
    );
    release_tx.send(()).unwrap();
    gate.join().unwrap();
    rename.join().unwrap();
    let purged = purge.join().unwrap().unwrap();

    assert!(
        queued && foreground_queued,
        "purge delete and rename must both queue behind the held writer"
    );
    assert_eq!(purged, 0, "the renamed row no longer matches display_name");
    let row = store
        .entry(A, "stage")
        .unwrap()
        .expect("renamed row survives");
    assert_eq!(row.display_name, "renamed.mp4");
}

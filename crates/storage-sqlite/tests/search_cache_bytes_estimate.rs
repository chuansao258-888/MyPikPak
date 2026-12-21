#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! SC-A2: `cache_bytes` estimates the account's cache from the generation
//! `indexed_entries` counters times the average size of a strided rowid sample.

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;
mod common;

use std::time::{Duration, Instant};

use budget_support::budget;
use common::search::A;
use mypikpak_core::search::ports::SearchIndexStore;
use mypikpak_storage_sqlite::{SqliteTransferStore, migrations};
use rusqlite::{Connection, params};

const EXACT_SUM_SQL: &str = "SELECT COALESCE(SUM(
        LENGTH(CAST(e.entry_id AS BLOB))
        + LENGTH(CAST(COALESCE(e.parent_id, '') AS BLOB))
        + LENGTH(CAST(e.display_name AS BLOB))
        + LENGTH(CAST(e.folded_name AS BLOB))
        + LENGTH(CAST(e.entry_kind AS BLOB))
        + LENGTH(CAST(e.category AS BLOB))
        + 32
     ), 0)
     FROM search_index_entries e
     JOIN search_index_generations g
       ON g.account_scope = e.account_scope AND g.generation = e.generation
     WHERE e.account_scope = ?1
       AND NOT (g.state = 'failed' AND g.error_code = 'retiring')";

fn seed_rows(path: &std::path::Path, account: &str, count: usize) {
    let mut conn = Connection::open(path).unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    let tx = conn.transaction().unwrap();
    tx.execute(
        "INSERT INTO search_index_generations(
           account_scope, generation, state, coverage, indexed_entries, started_at)
         VALUES (?1, 1, 'active', 'complete', ?2, 1)",
        params![account, count as i64],
    )
    .unwrap();
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO search_index_entries(
                   account_scope, generation, entry_id, parent_id, display_name,
                   folded_name, entry_kind, category, modified_at)
                 VALUES (?1, 1, ?2, NULL, ?3, ?3, 'file', 'doc', 10)",
            )
            .unwrap();
        for index in 0..count {
            // Name length grows with insertion position so a prefix-only sample
            // misses the population average by far more than 5%.
            let length = index * 120 / count;
            let name = format!("{}{index:05}", "x".repeat(length));
            stmt.execute(params![account, format!("id-{index:06}"), name])
                .unwrap();
        }
    }
    tx.commit().unwrap();
}

#[test]
fn sc_a2_estimate_within_five_percent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("estimate.sqlite3");
    const COUNT: usize = 20_000;
    seed_rows(&path, A, COUNT);
    let exact: i64 = Connection::open(&path)
        .unwrap()
        .query_row(EXACT_SUM_SQL, params![A], |row| row.get(0))
        .unwrap();
    let store = SqliteTransferStore::open(&path).unwrap();
    let estimated = store.cache_bytes(A).unwrap();
    eprintln!("sc_a2_estimate exact={exact} estimated={estimated}");
    assert!(exact > 0);
    let difference = (i128::from(estimated) - i128::from(exact)).abs();
    assert!(
        difference * 100 <= i128::from(exact) * 5,
        "estimate {estimated} must stay within 5% of exact {exact}"
    );
}

fn assert_within_five_percent(path: &std::path::Path, label: &str) {
    let exact: i64 = Connection::open(path)
        .unwrap()
        .query_row(EXACT_SUM_SQL, params![A], |row| row.get(0))
        .unwrap();
    let store = SqliteTransferStore::open(path).unwrap();
    let estimated = store.cache_bytes(A).unwrap();
    eprintln!("{label} exact={exact} estimated={estimated}");
    let difference = (i128::from(estimated) - i128::from(exact)).abs();
    assert!(exact > 0 && difference * 100 <= i128::from(exact) * 5);
}

/// SC-A2: fewer rows than samples still spreads over the whole table.
#[test]
fn sc_a2_small_table_is_sampled_to_its_end() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("small.sqlite3");
    seed_rows(&path, A, 700);
    assert_within_five_percent(&path, "sc_a2_small");
}

/// SC-A2: a large retiring generation in front of the live rows costs one
/// primary-key seek per sample, never a walk through the retiring rows.
#[test]
fn sc_a2_retiring_block_is_not_walked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("retiring.sqlite3");
    {
        let mut conn = Connection::open(&path).unwrap();
        migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO search_index_generations(
               account_scope, generation, state, coverage, error_code, indexed_entries, started_at)
             VALUES ('{A}', 1, 'failed', 'partial', 'retiring', 60000, 1),
                    ('{A}', 2, 'active', 'complete', NULL, 1000, 2);
             WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 60999)
             INSERT INTO search_index_entries(
               account_scope, generation, entry_id, display_name, folded_name, entry_kind, category)
             SELECT '{A}', CASE WHEN i < 60000 THEN 1 ELSE 2 END,
                    printf('id-%06d', i), printf('name-%06d', i), printf('name-%06d', i), 'file', 'doc'
             FROM n;"
        ))
        .unwrap();
    }
    let store = SqliteTransferStore::open(&path).unwrap();
    let started = Instant::now();
    let estimated = store.cache_bytes(A).unwrap();
    let elapsed = started.elapsed();
    eprintln!("sc_a2_retiring estimated={estimated} elapsed={elapsed:?}");
    assert!(estimated > 0);
    assert!(
        elapsed <= budget(Duration::from_millis(300)),
        "estimate walked the retiring rows: {elapsed:?}"
    );
}

#[test]
fn sc_a2_empty_is_zero() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.sqlite3");
    {
        let mut conn = Connection::open(&path).unwrap();
        migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    }
    let store = SqliteTransferStore::open(&path).unwrap();
    assert_eq!(store.cache_bytes(A).unwrap(), 0);
}

#[test]
fn sc_a2_plan_has_no_full_scan() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plan.sqlite3");
    {
        let mut conn = Connection::open(&path).unwrap();
        migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
        conn.execute(
            "INSERT INTO search_index_generations(
               account_scope, generation, state, coverage, indexed_entries, started_at)
             VALUES (?1, 1, 'active', 'complete', 1, 1)",
            params![A],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO search_index_entries(
               account_scope, generation, entry_id, display_name, folded_name,
               entry_kind, category)
             VALUES (?1, 1, 'one', 'one.txt', 'one.txt', 'file', 'doc')",
            params![A],
        )
        .unwrap();
    }
    let store = SqliteTransferStore::open(&path).unwrap();
    let plan = store.cache_bytes_query_plan_for_test(A).unwrap();
    eprintln!("sc_a2_plan_has_no_full_scan plan: {plan}");
    assert!(
        !plan.contains("SCAN search_index_entries"),
        "estimate must not scan the entries table: {plan}"
    );
    assert!(
        !plan.contains("idx_search_entries_parent"),
        "estimate must not walk the account's generation index: {plan}"
    );
    assert!(
        plan.contains("INTEGER PRIMARY KEY"),
        "sample rows must be found by primary-key rowid seeks: {plan}"
    );
}

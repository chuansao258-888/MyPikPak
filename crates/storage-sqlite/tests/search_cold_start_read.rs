#![allow(
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! FB-09b / STU-B02: at-scale measurement of local search read latency on an
//! index without `sqlite_stat1` (the store never runs ANALYZE), idle and while
//! background reconcile/l3 batches commit on the single writer. The
//! non-ignored gate is the query-plan assertions in
//! `store/search/query.rs` and `store/search/sorted_page.rs`.

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use common::search::{A, coverage};
use mypikpak_core::retry::sleep_blocking;
use mypikpak_core::search::ports::{IndexedEntry, SearchIndexStore};
use mypikpak_core::search::{IndexPatch, fold_name};
use mypikpak_core::tasks::{TaskRegistry, TaskScope};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind, SortDirection, SortField},
    search::SearchSortSpec,
};
use mypikpak_storage_sqlite::{SqliteTransferStore, monotonic_now};

fn entry(
    id: &str,
    name: &str,
    parent_id: Option<&str>,
    modified_at_ms: i64,
    category: EntryCategory,
) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.to_owned(),
        parent_id: parent_id.map(str::to_owned),
        display_name: name.to_owned(),
        folded_name: fold_name(name),
        entry_kind: EntryKind::File,
        category,
        size_bytes: Some(1024),
        content_hash: None,
        modified_at_ms: Some(modified_at_ms),
        created_at_ms: Some(modified_at_ms),
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    }
}

fn synthetic_entry(index: usize) -> IndexedEntry {
    let time = index as i64;
    let id = format!("id-{index:07}");
    let parent = format!("dir-{}", index % 256);
    let category = if index.is_multiple_of(3) {
        EntryCategory::Image
    } else {
        EntryCategory::Video
    };
    let name = if index.is_multiple_of(5_000) {
        format!("rarekey clip 海边视频 {index:07}.mp4")
    } else if index.is_multiple_of(100) {
        format!("midkey clip 海边视频 {index:07}.mp4")
    } else if index.is_multiple_of(2) {
        format!("commonclip 1080p 海边视频 {index:07}.mp4")
    } else {
        format!("photo 海边 图片 {index:07}.jpg")
    };
    entry(&id, &name, Some(&parent), time, category)
}

fn build_index(store: &Arc<SqliteTransferStore>, total: usize) -> i64 {
    let generation = store.begin_generation(A, 1).unwrap();
    let mut built = 0u64;
    for page in 0..total.div_ceil(500) {
        let start = page * 500;
        let end = (start + 500).min(total);
        let chunk: Vec<IndexedEntry> = (start..end).map(synthetic_entry).collect();
        built += chunk.len() as u64;
        store
            .commit_build_page(
                A,
                generation,
                &chunk,
                Some(&format!("tok-{page}")),
                None,
                256,
                built,
            )
            .unwrap();
    }
    store
        .activate_generation(A, generation, coverage(true), 256, total as u64, 2)
        .unwrap();
    generation
}

fn sql_default_sort() -> SearchSortSpec {
    SearchSortSpec {
        field: SortField::ModifiedAt,
        direction: SortDirection::Desc,
        folders_first: false,
    }
}

/// The UI/core default when no display mode is stored: `pin_folders_top = true`.
fn ui_default_sort() -> SearchSortSpec {
    SearchSortSpec {
        field: SortField::ModifiedAt,
        direction: SortDirection::Desc,
        folders_first: true,
    }
}

fn query_once(
    store: &SqliteTransferStore,
    generation: i64,
    keyword: &str,
    sort: SearchSortSpec,
) -> Duration {
    let folded = fold_name(keyword);
    let started = monotonic_now();
    let (rows, _sort_applied) = store
        .query_generations_sorted(A, &[generation], &folded, None, sort, None, 50)
        .unwrap();
    let elapsed = started.elapsed();
    assert!(
        rows.len() <= 50,
        "page must be bounded, got {} rows",
        rows.len()
    );
    elapsed
}

fn percentiles(samples: &mut [Duration]) -> (Duration, Duration) {
    samples.sort();
    let count = samples.len();
    let p50 = samples[(count - 1) / 2];
    let p95 = samples[(count * 95 / 100).min(count - 1)];
    (p50, p95)
}

/// FB-09b at-scale measurement (ignored; run once with `--ignored --nocapture`).
/// Builds a synthetic index (default 200 k rows; `MYPK_PERF_ROWS=1000000` for
/// 1 M) and records p50/p95 of the local search read idle and while a reconcile
/// writer keeps committing 200-row `ReconcileParent` batches on the single
/// writer (the log's reconcile path). Records both the SQL-default sort
/// (`NewestFirst`/bounded `build_query_sql`) and the UI default sort
/// (`folders_first = true`, bounded `load_bounded_candidates`).
#[test]
#[ignore]
fn measure_cold_start_search_latency() {
    let total: usize = std::env::var("MYPK_PERF_ROWS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(200_000);
    let iterations: usize = std::env::var("MYPK_PERF_ITERS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(7);

    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("mypikpak.sqlite3");
    let store = Arc::new(SqliteTransferStore::open(&db_path).unwrap());
    let build_started = monotonic_now();
    let generation = build_index(&store, total);
    eprintln!(
        "measure_cold_start_search_latency rows={total} build={:?}",
        build_started.elapsed()
    );

    {
        let observer = rusqlite::Connection::open_with_flags(
            &db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        for (label, sql) in [
            (
                "fts_candidate",
                r#"SELECT e.rowid
                   FROM search_index_fts f
                   JOIN search_index_entries e ON e.rowid = f.rowid
                   WHERE f.search_index_fts MATCH ?1
                     AND e.account_scope = ?2
                     AND e.generation = ?3
                   LIMIT ?4"#,
            ),
            (
                "name_index_candidate",
                r#"SELECT rowid FROM search_index_entries INDEXED BY search_index_entries_name
                   WHERE account_scope = ?1 AND generation = ?2
                     AND folded_name LIKE '%' || ?3 || '%' ESCAPE '\'
                   LIMIT ?4"#,
            ),
        ] {
            let plan: Vec<String> = observer
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map(
                    rusqlite::params!["\"rarekey\"", A, generation, 5001i64],
                    |row| row.get::<_, String>(3),
                )
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            eprintln!("plan {label}: {}", plan.join(" | "));
        }
    }

    let keywords = ["rarekey", "midkey", "commonclip", "海边"];

    // Idle baseline.
    for sort in [sql_default_sort(), ui_default_sort()] {
        for keyword in keywords {
            let _ = query_once(&store, generation, keyword, sort);
            let mut samples: Vec<Duration> = (0..iterations)
                .map(|_| query_once(&store, generation, keyword, sort))
                .collect();
            let (p50, p95) = percentiles(&mut samples);
            eprintln!(
                "idle folders_first={} keyword={keyword} p50={p50:?} p95={p95:?}",
                sort.folders_first
            );
        }
    }

    let cache_bytes_started = monotonic_now();
    let bytes = store.cache_bytes(A).unwrap();
    eprintln!(
        "cache_bytes={bytes} elapsed={:?}",
        cache_bytes_started.elapsed()
    );

    // Background reconcile/l3 write batches on the single writer.
    let stop = Arc::new(AtomicBool::new(false));
    let (batch_tx, batch_rx) = mpsc::channel::<Vec<Duration>>();
    let registry = TaskRegistry::new();
    {
        let store = Arc::clone(&store);
        let stop = Arc::clone(&stop);
        registry
            .spawn_os_thread("search-cold-start-writer", TaskScope::Global, move || {
                let parent = Some("reconcile-batch-root".to_owned());
                let mut round = 0i64;
                let mut local = Vec::new();
                while !stop.load(Ordering::Relaxed) {
                    let entries: Vec<IndexedEntry> = (0..200)
                        .map(|index| {
                            let serial = round * 200 + index;
                            entry(
                                &format!("batch-{round}-{index:03}"),
                                &format!("reconcile 海边视频 批次 {serial:07}.mp4"),
                                parent.as_deref(),
                                serial,
                                EntryCategory::Video,
                            )
                        })
                        .collect();
                    let patch = IndexPatch::ReconcileParent {
                        parent_id: parent.clone(),
                        entries,
                    };
                    let started = monotonic_now();
                    store.apply_active_patches(A, &[patch], None).unwrap();
                    local.push(started.elapsed());
                    round += 1;
                }
                let _ = batch_tx.send(local);
            })
            .unwrap();
    }

    // Let the writer get going before sampling reads.
    sleep_blocking(Duration::from_millis(50));

    for sort in [sql_default_sort(), ui_default_sort()] {
        for keyword in keywords {
            let _ = query_once(&store, generation, keyword, sort);
            let mut samples: Vec<Duration> = (0..iterations)
                .map(|_| query_once(&store, generation, keyword, sort))
                .collect();
            let (p50, p95) = percentiles(&mut samples);
            eprintln!(
                "writer-active folders_first={} keyword={keyword} p50={p50:?} p95={p95:?}",
                sort.folders_first
            );
        }
    }

    // Status read on the same read pool during the writer batches.
    let mut status_samples: Vec<Duration> = (0..iterations)
        .map(|_| {
            let started = monotonic_now();
            let _ = store.status(A).unwrap();
            started.elapsed()
        })
        .collect();
    let (status_p50, status_p95) = percentiles(&mut status_samples);
    eprintln!("writer-active status p50={status_p50:?} p95={status_p95:?}");

    stop.store(true, Ordering::Relaxed);
    let mut batches = batch_rx.recv().unwrap();
    let (batch_p50, batch_p95) = percentiles(&mut batches);
    let batch_max = batches.iter().copied().max().unwrap_or_default();
    eprintln!(
        "writer reconcile-batch rows=200 count={} p50={batch_p50:?} p95={batch_p95:?} max={batch_max:?}",
        batches.len()
    );
}

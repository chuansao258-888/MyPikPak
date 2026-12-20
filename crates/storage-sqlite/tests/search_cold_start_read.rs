#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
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

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use budget_support::budget;
use common::search::{A, coverage};
use mypikpak_core::retry::sleep_blocking;
use mypikpak_core::search::ports::{IndexedEntry, SearchIndexStore};
use mypikpak_core::search::{IndexPatch, fold_name};
use mypikpak_core::tasks::{TaskRegistry, TaskScope};
use mypikpak_core::transfers::ports::StorageError;
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind, SortDirection, SortField},
    search::SearchSortSpec,
};
use mypikpak_storage_sqlite::{SqliteTransferStore, StoreLane, monotonic_now};

const FOREGROUND_BOUND: Duration = Duration::from_millis(50);
const FIRST_ROWS_BOUND: Duration = Duration::from_millis(300);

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

/// G26-D / STU-B02+B03+B05: deterministic small CI fixture (kept non-ignored).
/// On a seeded search index, while a background batch holds the single writer,
/// the bounded sorted search must answer on the Read lane with a non-empty,
/// correctly sorted page within the 300 ms first-rows budget — asserted before
/// the writer is released — and a queued foreground write must overtake the
/// next background batch within the 50 ms budget after release. Cleanup is
/// guaranteed: the writer job itself bounds its wait, and the guard releases
/// and drains the gate on drop, also under panic or timeout. The at-scale
/// measurement stays the ignored benchmark below.
#[test]
fn search_sorted_read_under_held_writer_is_bounded() {
    struct WriterReleaseGuard {
        release: Option<mpsc::Sender<()>>,
        done: Option<mpsc::Receiver<bool>>,
    }
    impl Drop for WriterReleaseGuard {
        fn drop(&mut self) {
            if let Some(tx) = self.release.take() {
                let _ = tx.send(());
            }
            if let Some(rx) = self.done.take() {
                let _ = rx.recv_timeout(Duration::from_secs(15));
            }
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).unwrap());
    let generation = build_index(&store, 2_000);

    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (gate_done_tx, gate_done_rx) = mpsc::channel();
    let gate_store = Arc::clone(&store);
    let gate = thread::spawn(move || {
        let result = gate_store.dispatch(StoreLane::WriteBackground, move |conn| {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|_| StorageError::Failed)?;
            entered_tx.send(()).map_err(|_| StorageError::Failed)?;
            release_rx
                .recv_timeout(Duration::from_secs(10))
                .map_err(|_| StorageError::Failed)?;
            tx.commit().map_err(|_| StorageError::Failed)
        });
        let _ = gate_done_tx.send(result.is_ok());
    });
    let guard = WriterReleaseGuard {
        release: Some(release_tx),
        done: Some(gate_done_rx),
    };
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("background batch must enter and hold the single writer");

    // The search read must answer, sorted and non-empty, while the writer is held.
    let folded = fold_name("midkey");
    let started = monotonic_now();
    let (rows, _sort_applied) = store
        .query_generations_sorted(
            A,
            &[generation],
            &folded,
            None,
            sql_default_sort(),
            None,
            50,
        )
        .expect("Read lane must answer while the writer holds its transaction");
    let elapsed = started.elapsed();
    let first_rows_budget = budget(FIRST_ROWS_BOUND);
    eprintln!(
        "search_sorted_read_under_held_writer rows={} elapsed={elapsed:?} budget={first_rows_budget:?}",
        rows.len()
    );
    assert!(
        elapsed <= first_rows_budget,
        "bounded sorted search under a held writer took {elapsed:?} (budget {first_rows_budget:?})"
    );
    assert!(
        rows.len() >= 2,
        "seeded fixture must return a non-empty page, got {} rows",
        rows.len()
    );
    assert!(
        rows.len() <= 50,
        "page must stay bounded, got {} rows",
        rows.len()
    );
    for pair in rows.windows(2) {
        let (left, right) = (pair[0].modified_at_ms, pair[1].modified_at_ms);
        assert!(
            matches!((left, right), (Some(l), Some(r)) if l >= r),
            "page must be sorted by modified_at desc, got {left:?} before {right:?}"
        );
    }
    for row in &rows {
        assert!(
            row.folded_name.contains("midkey"),
            "row {} must match the keyword: {}",
            row.entry_id,
            row.folded_name
        );
    }

    // Queue a background batch, then a foreground write, both behind the gate.
    let (bg_tx, bg_rx) = mpsc::channel();
    let bg_store = Arc::clone(&store);
    let background = thread::spawn(move || {
        let _ = bg_store.dispatch(StoreLane::WriteBackground, move |_conn| {
            let _ = bg_tx.send(Instant::now());
            Ok(())
        });
    });
    thread::sleep(Duration::from_millis(50));
    let (fg_tx, fg_rx) = mpsc::channel();
    let fg_store = Arc::clone(&store);
    let foreground = thread::spawn(move || {
        let _ = fg_store.dispatch(StoreLane::WriteForeground, move |_conn| {
            let _ = fg_tx.send(Instant::now());
            Ok(())
        });
    });
    thread::sleep(Duration::from_millis(50));
    assert!(
        bg_rx.try_recv().is_err() && fg_rx.try_recv().is_err(),
        "both queued writes must still wait for the held writer"
    );

    // All search assertions above held while the writer was unreleased; release now.
    let released = Instant::now();
    drop(guard);
    let fg_at = fg_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("foreground write must run after release");
    let bg_at = bg_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("background batch must run after release");
    foreground.join().unwrap();
    background.join().unwrap();
    gate.join().unwrap();

    let fg_wait = fg_at.saturating_duration_since(released);
    let bg_wait = bg_at.saturating_duration_since(released);
    eprintln!(
        "search_sorted_read_under_held_writer fg_wait={fg_wait:?} bg_wait={bg_wait:?} \
         foreground_bound={:?}",
        budget(FOREGROUND_BOUND)
    );
    assert!(
        fg_at <= bg_at,
        "STU-B05: the foreground write must be admitted ahead of the queued background \
         batch (fg_wait={fg_wait:?} bg_wait={bg_wait:?})"
    );
    assert!(
        fg_wait <= budget(FOREGROUND_BOUND),
        "foreground write waited {fg_wait:?} after release (budget {FOREGROUND_BOUND:?})"
    );
}

/// FB-09b at-scale measurement (ignored; run once with `--ignored --nocapture`).
/// Builds a synthetic index (default 200 k rows; `MYPK_PERF_ROWS=1000000` for
/// 1 M) and records p50/p95 of the local search read idle and while a reconcile
/// writer keeps committing 200-row `ReconcileParent` batches on the single
/// writer (the log's reconcile path). Records both the SQL-default sort
/// (`NewestFirst`/bounded `build_query_sql`) and the UI default sort
/// (`folders_first = true`, bounded `load_bounded_candidates`).
#[test]
#[ignore = "perf: STU-B02, 200k-row index (MYPK_PERF_ROWS for 1M)"]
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
            assert!(
                p95 <= budget(Duration::from_millis(300)),
                "idle {keyword} p95 {p95:?}"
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
            assert!(
                p95 <= budget(Duration::from_millis(300)),
                "writer-active {keyword} p95 {p95:?}"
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

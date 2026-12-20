use super::{
    A, Connection, EntryCategory, EntryKind, SearchIndexStore, SqliteTransferStore, WorkCoverage,
    WorkStore, coverage, params, row,
};
use crate::budget_support::budget;
use mypikpak_core::{
    search::{LIST_ALL_PAGE_SIZE, ports::IndexedEntry},
    transfers::ports::StorageError,
};
use std::{
    fmt::Arguments,
    fs::OpenOptions,
    io::Write,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use tempfile::TempDir;

const FOLDERS: usize = 500;

#[path = "fixture.rs"]
mod fixture;
use fixture::{Fixture, build_fixture};

#[test]
#[ignore = "perf: 1M-row index, work summaries"]
fn col_3b_summaries_200_folders_budget_on_1m() {
    measure(200);
}

#[test]
#[ignore = "perf: 1M-row index, work summaries"]
fn col_3b_summaries_500_folders_budget_on_1m() {
    measure(500);
}

fn measure(folders: usize) {
    static FIXTURE: Mutex<Option<Fixture>> = Mutex::new(None);
    let fixture = FIXTURE.lock().unwrap().take().unwrap_or_else(build_fixture);
    let ids = (0..folders).map(|i| format!("f{i:04}")).collect::<Vec<_>>();
    let path = fixture.path();
    let sql = SqliteTransferStore::work_summary_query_for_test();
    let plan = Connection::open(&path)
        .unwrap()
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap()
        .query_map(params![A, fixture.generation, "f0000"], |r| {
            r.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ");
    report(format_args!(
        "COL-3 BE-R2 production C {folders} EXPLAIN: {plan}"
    ));
    assert!(plan.contains("idx_search_entries_parent"), "{plan}");
    let read = |store: &SqliteTransferStore| {
        let rows = store.read_works(A, &ids, false).unwrap();
        assert_eq!(rows.len(), folders);
        assert!(
            rows.iter()
                .all(|work| work.children.len() == 30 && work.coverage == WorkCoverage::Complete)
        );
    };
    read(&fixture.store);
    let warm = best_of_5(|| elapsed(|| read(&fixture.store)));
    report(format_args!(
        "COL-3 BE-R2 production C {folders} warm best-of-5: {warm} ms"
    ));
    assert!(
        within(warm, if folders == 200 { 40 } else { 100 }),
        "C warm {folders}: {warm} ms"
    );
    let cold = best_of_5(|| {
        let store = SqliteTransferStore::open(&path).unwrap();
        elapsed(|| read(&store))
    });
    report(format_args!(
        "COL-3 BE-R2 production C {folders} cold best-of-5: {cold} ms"
    ));
    let rebuilding = best_of_5(|| during_rebuild(&fixture, || read(&fixture.store)));
    report(format_args!(
        "COL-3 BE-R2 production C {folders} rebuilding best-of-5: {rebuilding} ms"
    ));
    if folders == 200 {
        assert!(within(cold, 120), "C cold {folders}: {cold} ms");
        assert!(
            within(rebuilding, 60),
            "C rebuilding {folders}: {rebuilding} ms"
        );
        if std::env::var_os("COL3_PERF_SHARE_FIXTURES").is_some() {
            *FIXTURE.lock().unwrap() = Some(fixture);
        }
    }
}

fn within(measured_ms: u128, limit_ms: u64) -> bool {
    measured_ms <= budget(Duration::from_millis(limit_ms)).as_millis()
}

fn report(args: Arguments<'_>) {
    eprintln!("{args}");
    if let Some(path) = std::env::var_os("COL3_PERF_LOG") {
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        writeln!(log, "{args}").unwrap();
    }
}

fn best_of_5(mut run: impl FnMut() -> u128) -> u128 {
    (0..5).map(|_| run()).min().unwrap()
}

fn elapsed(run: impl FnOnce()) -> u128 {
    let start = Instant::now();
    run();
    start.elapsed().as_millis()
}

fn during_rebuild(fixture: &Fixture, run: impl FnOnce()) -> u128 {
    let generation = fixture.store.begin_generation(A, 3).unwrap();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let writer = Arc::clone(&fixture.store);
    let thread = std::thread::spawn(move || {
        writer.submit_background_for_test(move |conn| {
            let failed = |_| StorageError::Failed;
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(failed)?;
            entered_tx.send(()).map_err(|_| StorageError::Failed)?;
            let mut stmt = tx.prepare(
                "INSERT INTO search_index_entries(account_scope,generation,entry_id,display_name,folded_name,entry_kind,category,size_bytes)
                 VALUES(?1,?2,?3,?3,?3,'file','doc',1)"
            ).map_err(failed)?;
            for i in 0..LIST_ALL_PAGE_SIZE {
                stmt.execute(params![A, generation, format!("rebuild{i:07}")]).map_err(failed)?;
            }
            drop(stmt);
            tx.commit().map_err(failed)
        }).unwrap();
        done_tx.send(()).unwrap();
    });
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let time = elapsed(run);
    done_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    thread.join().unwrap();
    time
}

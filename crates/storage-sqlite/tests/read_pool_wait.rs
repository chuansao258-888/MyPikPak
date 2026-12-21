#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use mypikpak_core::transfers::ports::StorageError;
use mypikpak_storage_sqlite::{SqliteTransferStore, StoreLane};

const WAIT_BOUND: Duration = Duration::from_secs(5);

fn open_store(name: &str) -> (tempfile::TempDir, Arc<SqliteTransferStore>) {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join(name)).unwrap());
    (dir, store)
}

/// SC-A4: a waiting reader takes the first read connection returned, never a
/// fixed slot. With one connection held for the whole check, six queued
/// readers still finish once two of the three connections come back.
#[test]
fn sc_a4_waiting_readers_use_the_first_free_connection() {
    let (_dir, store) = open_store("read-pool-first-free.sqlite3");

    let (entered_tx, entered_rx) = mpsc::channel();
    let mut releases = Vec::new();
    let mut holders = Vec::new();
    for _ in 0..3 {
        let (release_tx, release_rx) = mpsc::channel::<()>();
        releases.push(release_tx);
        let hold_store = Arc::clone(&store);
        let entered = entered_tx.clone();
        holders.push(thread::spawn(move || {
            hold_store
                .dispatch(StoreLane::Read, move |_conn| {
                    entered.send(()).map_err(|_| StorageError::Failed)?;
                    release_rx
                        .recv_timeout(Duration::from_secs(60))
                        .map_err(|_| StorageError::Failed)?;
                    Ok(())
                })
                .unwrap();
        }));
    }
    for _ in 0..3 {
        entered_rx
            .recv_timeout(budget(WAIT_BOUND))
            .expect("all three read connections must be held");
    }

    let (queued_tx, queued_rx) = mpsc::channel();
    let (reader_tx, reader_rx) = mpsc::channel();
    let mut readers = Vec::new();
    for _ in 0..6 {
        let reader_store = Arc::clone(&store);
        let reader_tx = reader_tx.clone();
        let queued_tx = queued_tx.clone();
        readers.push(thread::spawn(move || {
            let _ = queued_tx.send(());
            let result = reader_store.dispatch(StoreLane::Read, |conn| {
                conn.query_row("SELECT 42", [], |row| row.get::<_, i64>(0))
                    .map_err(|_| StorageError::Failed)
            });
            let _ = reader_tx.send(result.map(|value| value == 42));
        }));
    }
    drop(queued_tx);
    drop(reader_tx);
    for _ in 0..6 {
        queued_rx
            .recv_timeout(budget(WAIT_BOUND))
            .expect("six readers must start");
    }
    // Let the six readers reach the read pool and queue behind the holders.
    thread::sleep(Duration::from_millis(100));

    // Release two of the three holders; the third connection stays held.
    let mut releases = releases.into_iter();
    releases.next().unwrap().send(()).unwrap();
    releases.next().unwrap().send(()).unwrap();
    let held_release = releases.next().unwrap();

    let deadline = Instant::now() + budget(WAIT_BOUND);
    let mut finished = 0usize;
    while finished < 6 {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match reader_rx.recv_timeout(remaining) {
            Ok(Ok(true)) => finished += 1,
            Ok(Ok(false)) => panic!("reader returned the wrong value"),
            Ok(Err(_)) => panic!("a queued reader failed"),
            Err(_) => break,
        }
    }
    assert_eq!(
        finished, 6,
        "all six queued readers must finish while one read connection stays held"
    );

    held_release.send(()).unwrap();
    for holder in holders {
        holder.join().unwrap();
    }
    for reader in readers {
        reader.join().unwrap();
    }
}

/// SC-A4: a job that panics does not shrink the pool; its connection returns
/// and three gated read jobs can still run at the same time afterwards.
#[test]
fn sc_a4_connection_returns_after_a_panicking_job() {
    let (_dir, store) = open_store("read-pool-panic.sqlite3");

    let panicked = catch_unwind(AssertUnwindSafe(|| {
        store
            .dispatch(StoreLane::Read, |_conn| -> Result<(), StorageError> {
                panic!("job panic")
            })
            .unwrap();
    }));
    assert!(
        panicked.is_err(),
        "the job panic must propagate through dispatch"
    );

    let (entered_tx, entered_rx) = mpsc::channel();
    let mut releases = Vec::new();
    let mut jobs = Vec::new();
    for _ in 0..3 {
        let (release_tx, release_rx) = mpsc::channel::<()>();
        releases.push(release_tx);
        let job_store = Arc::clone(&store);
        let entered = entered_tx.clone();
        jobs.push(thread::spawn(move || {
            job_store
                .dispatch(StoreLane::Read, move |_conn| {
                    entered.send(()).map_err(|_| StorageError::Failed)?;
                    release_rx
                        .recv_timeout(Duration::from_secs(60))
                        .map_err(|_| StorageError::Failed)?;
                    Ok(())
                })
                .unwrap();
        }));
    }
    for _ in 0..3 {
        entered_rx
            .recv_timeout(budget(WAIT_BOUND))
            .expect("three read connections must still run at the same time after a panic");
    }
    for release in releases {
        release.send(()).unwrap();
    }
    for job in jobs {
        job.join().unwrap();
    }
}

/// SC-A4: opening a store, finishing a read and dropping the store is bounded.
#[test]
fn sc_a4_drop_with_no_reader_is_clean() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let store = SqliteTransferStore::open(&dir.path().join("read-pool-drop.sqlite3")).unwrap();
    let value = store
        .dispatch(StoreLane::Read, |conn| {
            conn.query_row("SELECT 1", [], |row| row.get::<_, i64>(0))
                .map_err(|_| StorageError::Failed)
        })
        .unwrap();
    assert_eq!(value, 1);
    drop(store);
    let elapsed = started.elapsed();
    eprintln!("sc_a4 open-read-drop elapsed={elapsed:?}");
    assert!(
        elapsed <= budget(WAIT_BOUND),
        "opening, reading and dropping an idle store took {elapsed:?}"
    );
}

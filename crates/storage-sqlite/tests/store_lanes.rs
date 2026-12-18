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
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use mypikpak_core::transfers::ports::StorageError;
use mypikpak_storage_sqlite::{SqliteTransferStore, StoreLane};

const FOREGROUND_BOUND: Duration = Duration::from_millis(50);

/// STU-B03: the Read lane runs on the WAL read pool while the writer is held.
#[test]
fn store_lane_read_uses_pool() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("lane-read.sqlite3")).unwrap());
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let writer_store = Arc::clone(&store);
    let writer = thread::spawn(move || {
        writer_store
            .dispatch(StoreLane::WriteForeground, move |conn| {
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
        .expect("writer lane must hold the transaction");

    let reader_store = Arc::clone(&store);
    let (read_tx, read_rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        let result = reader_store.dispatch(StoreLane::Read, |conn| {
            let value: i64 = conn
                .query_row("SELECT 42", [], |row| row.get(0))
                .map_err(|_| StorageError::Failed)?;
            let query_only: i64 = conn
                .pragma_query_value(None, "query_only", |row| row.get(0))
                .map_err(|_| StorageError::Failed)?;
            Ok((value, query_only))
        });
        let _ = read_tx.send(result);
    });
    let read = read_rx.recv_timeout(Duration::from_secs(2));
    release_tx.send(()).unwrap();
    writer.join().unwrap();
    reader.join().unwrap();

    let (value, query_only) = read
        .expect("Read lane must answer while the writer holds its transaction")
        .unwrap();
    assert_eq!(value, 42);
    assert_eq!(
        query_only, 1,
        "Read lane must use a read-only pool connection"
    );
}

/// STU-B05: a foreground write queued after background batches runs first.
#[test]
fn store_lane_foreground_ahead_of_background() {
    let dir = tempfile::tempdir().unwrap();
    let store =
        Arc::new(SqliteTransferStore::open(&dir.path().join("lane-priority.sqlite3")).unwrap());
    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));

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

    let background_store = Arc::clone(&store);
    let background_log = Arc::clone(&log);
    let background = thread::spawn(move || {
        background_store
            .dispatch(StoreLane::WriteBackground, move |_conn| {
                background_log.lock().unwrap().push("background");
                Ok(())
            })
            .unwrap();
    });
    thread::sleep(Duration::from_millis(50));

    let (ran_tx, ran_rx) = mpsc::channel();
    let foreground_store = Arc::clone(&store);
    let foreground_log = Arc::clone(&log);
    let foreground = thread::spawn(move || {
        foreground_store
            .dispatch(StoreLane::WriteForeground, move |_conn| {
                foreground_log.lock().unwrap().push("foreground");
                let _ = ran_tx.send(Instant::now());
                Ok(())
            })
            .unwrap();
    });
    thread::sleep(Duration::from_millis(50));

    let released = Instant::now();
    release_tx.send(()).unwrap();
    let ran_at = ran_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("foreground lane job must run");
    foreground.join().unwrap();
    background.join().unwrap();
    gate.join().unwrap();

    assert_eq!(*log.lock().unwrap(), vec!["foreground", "background"]);
    let waited = ran_at.saturating_duration_since(released);
    eprintln!(
        "store_lane_foreground_ahead_of_background waited={waited:?} budget={:?}",
        budget(FOREGROUND_BOUND)
    );
    assert!(
        waited <= budget(FOREGROUND_BOUND),
        "foreground job waited {waited:?} after the background batch released (bound {FOREGROUND_BOUND:?})"
    );
}

/// BE-R5: wiring/proxy.rs holds no SQL or raw connection; preference SQL lives in storage.
#[test]
fn proxy_sql_lives_in_store() {
    let proxy = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../desktop/src/wiring/proxy.rs"
    ));
    let upper = proxy.to_ascii_uppercase();
    for forbidden in [
        "SELECT ",
        "INSERT INTO ",
        "UPDATE ",
        "DELETE FROM ",
        "CREATE TABLE ",
        "CONNECTION::OPEN",
        "RUSQLITE",
    ] {
        assert!(
            !upper.contains(forbidden),
            "wiring/proxy.rs must keep SQL in storage-sqlite (found {forbidden})"
        );
    }
    assert!(proxy.contains("read_boot_preferences"));
    let preferences = include_str!("../src/store/preferences.rs");
    assert!(preferences.contains("INSERT INTO user_preferences"));
}

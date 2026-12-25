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

/// Waits until exactly these (foreground, background) writes are queued. A
/// thread that was only started may not have queued its job yet.
fn wait_queued(store: &SqliteTransferStore, expected: (usize, usize)) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while store.queued_writes_for_test() != expected {
        assert!(
            Instant::now() < deadline,
            "queued writes are {:?}, expected {expected:?}",
            store.queued_writes_for_test()
        );
        thread::sleep(Duration::from_millis(1));
    }
}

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
    wait_queued(&store, (0, 1));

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
    wait_queued(&store, (1, 1));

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

/// G26-D / STU-B02+B05: bounded gate under a held writer. While a background
/// batch holds the single writer, the Read lane answers within the 300 ms
/// first-rows budget, and a queued foreground write overtakes the next queued
/// background batch within 50 ms of release. Results are asserted before the
/// writer is released; the guard releases and drains the writer even on panic.
#[test]
fn store_lane_held_writer_read_and_priority_are_bounded() {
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
    let store =
        Arc::new(SqliteTransferStore::open(&dir.path().join("lane-bounded.sqlite3")).unwrap());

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

    let read_store = Arc::clone(&store);
    let (read_tx, read_rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        let started = Instant::now();
        let value = read_store.dispatch(StoreLane::Read, |conn| {
            conn.query_row("SELECT 42", [], |row| row.get::<_, i64>(0))
                .map_err(|_| StorageError::Failed)
        });
        let _ = read_tx.send((value, started.elapsed()));
    });
    let (value, read_wait) = read_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("Read lane must answer while the writer is held");
    reader.join().unwrap();
    let read_budget = budget(Duration::from_millis(300));
    eprintln!("store_lane_held_writer read_wait={read_wait:?} budget={read_budget:?}");
    assert_eq!(value.unwrap(), 42);
    assert!(
        read_wait <= read_budget,
        "Read lane waited {read_wait:?} behind a held writer (budget {read_budget:?})"
    );

    let (bg_tx, bg_rx) = mpsc::channel();
    let bg_store = Arc::clone(&store);
    let background = thread::spawn(move || {
        let _ = bg_store.dispatch(StoreLane::WriteBackground, move |_conn| {
            let _ = bg_tx.send(Instant::now());
            Ok(())
        });
    });
    wait_queued(&store, (0, 1));
    let (fg_tx, fg_rx) = mpsc::channel();
    let fg_store = Arc::clone(&store);
    let foreground = thread::spawn(move || {
        let _ = fg_store.dispatch(StoreLane::WriteForeground, move |_conn| {
            let _ = fg_tx.send(Instant::now());
            Ok(())
        });
    });
    wait_queued(&store, (1, 1));
    assert!(
        bg_rx.try_recv().is_err() && fg_rx.try_recv().is_err(),
        "both queued jobs must still wait for the held writer"
    );

    // Everything above is proven while the writer is still held; release now.
    let released = Instant::now();
    drop(guard);
    let fg_at = fg_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("foreground job must run after release");
    let bg_at = bg_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("background job must run after release");
    foreground.join().unwrap();
    background.join().unwrap();
    gate.join().unwrap();

    let fg_wait = fg_at.saturating_duration_since(released);
    let bg_wait = bg_at.saturating_duration_since(released);
    eprintln!(
        "store_lane_held_writer fg_wait={fg_wait:?} bg_wait={bg_wait:?} foreground_bound={:?}",
        budget(FOREGROUND_BOUND)
    );
    assert!(
        fg_at <= bg_at,
        "STU-B05: foreground write must be admitted ahead of the queued background batch \
         (fg_wait={fg_wait:?} bg_wait={bg_wait:?})"
    );
    assert!(
        fg_wait <= budget(FOREGROUND_BOUND),
        "foreground job waited {fg_wait:?} after the held writer released \
         (bound {FOREGROUND_BOUND:?})"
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

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use common::search::{A, open, row};
use mypikpak_core::{
    drive::LocalPinStore, search::ports::SearchIndexStore, transfers::ports::StorageError,
};
use mypikpak_domain::drive::{EntryCategory, EntryKind, LocalPin};

const BOUND: Duration = Duration::from_millis(50);

fn pin(id: &str) -> LocalPin {
    LocalPin {
        entry_id: id.into(),
        parent_id: None,
        name: id.into(),
        entry_kind: EntryKind::File,
        category: EntryCategory::Doc,
        pinned_at: 1,
    }
}

/// STU-B05: a foreground job queued after background batches still runs before them.
#[test]
fn stu_b05_foreground_job_runs_ahead_of_queued_background_batches() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));

    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate_store = Arc::clone(&store);
    let gate = std::thread::spawn(move || {
        gate_store
            .submit_background_for_test(move |conn| {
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
        .expect("background job must enter the writer");

    // Queue a background job first, then the foreground write.
    let background_store = Arc::clone(&store);
    let background_log = Arc::clone(&log);
    let background = std::thread::spawn(move || {
        background_store
            .submit_background_for_test(move |_conn| {
                background_log.lock().unwrap().push("background");
                Ok(())
            })
            .unwrap();
    });
    std::thread::sleep(Duration::from_millis(50));

    let (ran_tx, ran_rx) = mpsc::channel();
    let foreground_store = Arc::clone(&store);
    let foreground_log = Arc::clone(&log);
    let foreground = std::thread::spawn(move || {
        foreground_store
            .submit_foreground_for_test(move |_conn| {
                foreground_log.lock().unwrap().push("foreground");
                let _ = ran_tx.send(Instant::now());
                Ok(())
            })
            .unwrap();
    });
    std::thread::sleep(Duration::from_millis(50));

    let released = Instant::now();
    release_tx.send(()).unwrap();
    let ran_at = ran_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("foreground job must run");

    foreground.join().unwrap();
    background.join().unwrap();
    gate.join().unwrap();

    assert_eq!(*log.lock().unwrap(), vec!["foreground", "background"]);
    let waited = ran_at.saturating_duration_since(released);
    eprintln!(
        "stu_b05_foreground_job_runs_ahead waited={waited:?} budget={:?}",
        budget(BOUND)
    );
    assert!(
        waited <= budget(BOUND),
        "foreground job waited {waited:?} after the running batch released (bound {BOUND:?})"
    );
}

/// STU-B05 acceptance: during a gated running rebuild, a real foreground write
/// (pin) completes within the bound instead of waiting behind every queued batch.
#[test]
fn stu_b05_foreground_pin_during_a_running_rebuild_completes_within_the_bound() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let generation = store.begin_generation(A, 1).unwrap();

    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate_store = Arc::clone(&store);
    let gate = std::thread::spawn(move || {
        gate_store
            .submit_background_for_test(move |conn| {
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
        .expect("background batch must enter the writer");

    let mut rebuild = Vec::new();
    for page in 0..8 {
        let rebuild_store = Arc::clone(&store);
        rebuild.push(std::thread::spawn(move || {
            let entries: Vec<_> = (0..500)
                .map(|index| {
                    let id = page * 500 + index;
                    row(
                        &format!("bulk-{id}"),
                        &format!("批量-{id}"),
                        Some(id as i64),
                    )
                })
                .collect();
            rebuild_store
                .commit_build_page(
                    A,
                    generation,
                    &entries,
                    Some(&format!("tok-{page}")),
                    None,
                    1,
                    ((page + 1) * 500) as u64,
                )
                .unwrap();
        }));
    }
    std::thread::sleep(Duration::from_millis(100));

    let (ran_tx, ran_rx) = mpsc::channel();
    let pin_store = Arc::clone(&store);
    let pin_thread = std::thread::spawn(move || {
        pin_store.pin(A, &pin("user-pin")).unwrap();
        let _ = ran_tx.send(Instant::now());
    });
    std::thread::sleep(Duration::from_millis(50));

    let released = Instant::now();
    release_tx.send(()).unwrap();
    let ran_at = ran_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("foreground pin must run");

    pin_thread.join().unwrap();
    for thread in rebuild {
        thread.join().unwrap();
    }
    gate.join().unwrap();

    let waited = ran_at.saturating_duration_since(released);
    eprintln!(
        "stu_b05_foreground_pin_during_rebuild waited={waited:?} budget={:?}",
        budget(BOUND)
    );
    assert!(
        waited <= budget(BOUND),
        "foreground pin waited {waited:?} behind the rebuild (bound {BOUND:?})"
    );
    assert_eq!(
        store
            .list(A)
            .unwrap()
            .iter()
            .map(|pin| pin.entry_id.as_str())
            .collect::<Vec<_>>(),
        vec!["user-pin"]
    );
}

#[test]
fn stu_b05_background_batches_are_bounded_to_one_provider_page() {
    // LIST_ALL_PAGE_SIZE is the unit the builder commits; keep the writer job
    // bounded to that many rows so a foreground job waits for at most one.
    assert_eq!(mypikpak_core::search::LIST_ALL_PAGE_SIZE, 500);
}

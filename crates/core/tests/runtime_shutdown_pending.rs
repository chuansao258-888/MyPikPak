//! G26-T: shutdown with pending jobs. A job still blocked on its backend
//! signal, a running poller and a live OS thread must all stop inside the
//! global deadline, their late completions must not land as writes, and a
//! clone of the shared registry must observe the emptied state.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

use mypikpak_core::tasks::{PollSpec, PollTick, TaskRegistry, TaskScope};

/// Stay below `limits::SHUTDOWN_DEADLINE_MS` (2 s, crate-internal): cooperative
/// pending jobs must stop far earlier than the global deadline.
const COOPERATIVE_SHUTDOWN_BUDGET: Duration = Duration::from_secs(1);

#[tokio::test]
async fn shutdown_cancels_pending_job_and_stops_poller() {
    let registry = TaskRegistry::default();
    let twin = registry.clone();
    let writes: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));

    // Async job pending on a backend signal it will never receive in time.
    let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
    let job_writes = Arc::clone(&writes);
    let job = twin.spawn("pending-job", TaskScope::Global, async move {
        let _ = release_rx.await;
        job_writes.lock().unwrap().push("late-write");
    });
    // Running poller through the twin clone, so the shared registry view is
    // exercised as well.
    let ticks = Arc::new(AtomicUsize::new(0));
    let poller_ticks = Arc::clone(&ticks);
    let _poller = twin.spawn_poller(
        "pending-poller",
        TaskScope::Global,
        PollSpec::new(10),
        move |_state| {
            let poller_ticks = Arc::clone(&poller_ticks);
            async move {
                poller_ticks.fetch_add(1, Ordering::SeqCst);
                PollTick::Active
            }
        },
    );
    // Cooperative OS thread with a stop callback.
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
    let os_stopped = Arc::new(AtomicBool::new(false));
    let os_flag = Arc::clone(&os_stopped);
    registry
        .spawn_os_thread_with_stop(
            "pending-os",
            TaskScope::Global,
            move || {
                let _ = stop_tx.send(());
            },
            move || {
                let _ = entered_tx.send(());
                if stop_rx.recv_timeout(Duration::from_secs(5)).is_ok() {
                    os_flag.store(true, Ordering::SeqCst);
                }
            },
        )
        .expect("OS thread starts");
    entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("OS thread entered");

    for _ in 0..50 {
        if ticks.load(Ordering::SeqCst) >= 2 && registry.active_count() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        ticks.load(Ordering::SeqCst) >= 2,
        "poller was running before shutdown"
    );
    assert_eq!(
        registry.active_count(),
        3,
        "all entries registered via the clone"
    );

    let began = Instant::now();
    registry.shutdown().await;
    let elapsed = began.elapsed();
    assert!(
        elapsed < COOPERATIVE_SHUTDOWN_BUDGET,
        "cooperative pending jobs stop before the global deadline: {elapsed:?}"
    );

    // The pending job was cancelled while waiting: releasing it afterwards
    // cannot produce a write.
    tokio::task::yield_now().await;
    assert!(
        release_tx.send(()).is_err(),
        "shutdown dropped the pending job's receiver"
    );
    let outcome = tokio::time::timeout(Duration::from_secs(1), job)
        .await
        .expect("cancelled job settles");
    assert!(outcome.is_err(), "pending job reports cancellation");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        writes.lock().unwrap().is_empty(),
        "released-after-shutdown job leaked a write: {:?}",
        writes.lock().unwrap()
    );

    // The poller stopped: its tick count is frozen.
    let frozen = ticks.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(ticks.load(Ordering::SeqCst), frozen, "poller kept ticking");

    // The OS thread saw its stop callback and exited.
    assert!(os_stopped.load(Ordering::SeqCst));

    assert_eq!(registry.active_count(), 0);
    assert!(registry.active_names().is_empty());
    assert_eq!(
        twin.active_count(),
        0,
        "the shared registry emptied via the clone"
    );
}

#[tokio::test]
async fn shutdown_with_empty_and_completed_registry_is_bounded() {
    let registry = TaskRegistry::default();
    let done = registry.spawn("short", TaskScope::Global, async { 1_u8 });
    assert_eq!(done.await.unwrap(), 1);
    let began = Instant::now();
    registry.shutdown().await;
    assert!(began.elapsed() < Duration::from_millis(500));
    assert_eq!(registry.active_count(), 0);
    registry.shutdown().await;
    assert!(began.elapsed() < Duration::from_millis(1_000));
}

//! G26-T: account-switch fencing through the public `mypikpak_core::tasks`
//! facade: an old account's running jobs are cancelled and their effects
//! cannot land after the switch, late spawns on the stale fence are rejected,
//! and new-account tasks are accepted immediately.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_core::tasks::{AccountFence, PollSpec, PollTick, TaskRegistry, TaskScope};

#[tokio::test(start_paused = true)]
async fn switch_stops_old_poller_and_rejects_stale_fence_write() {
    let registry = TaskRegistry::default();
    registry.switch_account(None, Some("acc-a")).await;
    let old_fence = registry.active_fence().expect("acc-a is active");
    assert_eq!(old_fence.account(), "acc-a");

    let writes: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
    let poller_writes = Arc::clone(&writes);
    let _poller = registry.spawn_poller(
        "fence.poller",
        registry.active_scope(),
        PollSpec::new(10),
        move |_state| {
            let poller_writes = Arc::clone(&poller_writes);
            async move {
                poller_writes.lock().unwrap().push("a-before");
                PollTick::Active
            }
        },
    );
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let before_switch = {
        let guard = writes.lock().unwrap();
        assert!(
            guard.iter().filter(|w| **w == "a-before").count() >= 5,
            "old-account poller must have been writing before the switch: {guard:?}"
        );
        guard.len()
    };

    let cancelled = registry.switch_account(Some("acc-a"), Some("acc-b")).await;
    assert_eq!(cancelled, 1, "the old account's poller entry was taken");

    // Observation window: the cancelled poller must not add any write.
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    assert_eq!(
        writes.lock().unwrap().len(),
        before_switch,
        "old-account poller leaked writes after the switch"
    );
    assert!(
        !registry.active_names().iter().any(|n| n == "fence.poller"),
        "old poller must not stay registered"
    );

    // A late write job on the stale fence is rejected without running.
    let stale_writes = Arc::clone(&writes);
    let late = registry.spawn("late-a", TaskScope::account(old_fence), async move {
        stale_writes.lock().unwrap().push("a-leak");
    });
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(1), late)
        .await
        .expect("stale-fence spawn settles");
    assert!(outcome.is_err(), "stale-fence write job is rejected");
    assert!(
        !writes.lock().unwrap().contains(&"a-leak"),
        "rejected stale-fence job must never run its write"
    );

    // New-account tasks are accepted and their writes land.
    let new_fence: AccountFence = registry.active_fence().expect("acc-b is active");
    assert_eq!(new_fence.account(), "acc-b");
    let fresh_writes = Arc::clone(&writes);
    registry
        .spawn("new-b", TaskScope::account(new_fence), async move {
            fresh_writes.lock().unwrap().push("b-new");
        })
        .await
        .expect("new-account task is accepted");
    assert!(writes.lock().unwrap().contains(&"b-new"));
    registry.shutdown().await;
}

#[test]
fn os_thread_job_cancelled_by_switch_never_writes_after_late_release() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    let registry = TaskRegistry::with_runtime(runtime.handle());
    runtime.block_on(registry.switch_account(None, Some("acc-a")));

    let writes: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let exited = Arc::new(AtomicBool::new(false));

    let thread_writes = Arc::clone(&writes);
    let thread_exited = Arc::clone(&exited);
    registry
        .spawn_os_thread_with_stop(
            "old-os-job",
            registry.active_scope(),
            move || {
                let _ = stop_tx.send(());
            },
            move || {
                let _ = entered_tx.send(());
                let guard = std::time::Instant::now();
                loop {
                    if stop_rx
                        .recv_timeout(std::time::Duration::from_millis(5))
                        .is_ok()
                    {
                        thread_exited.store(true, Ordering::SeqCst);
                        return;
                    }
                    if release_rx.try_recv().is_ok() {
                        // Without fencing this lands as a cross-account write.
                        thread_writes.lock().unwrap().push("a-leak".to_owned());
                        return;
                    }
                    assert!(
                        guard.elapsed() < std::time::Duration::from_secs(10),
                        "thread never saw a stop or release"
                    );
                }
            },
        )
        .expect("old-account OS job starts");
    entered_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("OS job entered");

    let cancelled = runtime.block_on(registry.switch_account(Some("acc-a"), Some("acc-b")));
    assert_eq!(cancelled, 1, "the old account's OS entry was taken");
    assert!(
        exited.load(Ordering::SeqCst),
        "switch awaited the OS thread to its stop, not just signalled it"
    );

    // A completion released after the switch must not leak a write.
    let _ = release_tx.send(());
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(
        writes.lock().unwrap().is_empty(),
        "cancelled old-account job leaked a write: {:?}",
        writes.lock().unwrap()
    );

    // New-account task is accepted after the switch.
    let new_writes = Arc::clone(&writes);
    let new_fence = registry.active_fence().expect("acc-b is active");
    let handle = registry.spawn("new-b", TaskScope::account(new_fence), async move {
        new_writes.lock().unwrap().push("b-new".to_owned());
    });
    runtime
        .block_on(handle)
        .expect("new-account task completes");
    assert_eq!(*writes.lock().unwrap(), vec!["b-new".to_owned()]);
    runtime.block_on(registry.shutdown());
}

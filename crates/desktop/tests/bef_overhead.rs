#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! BEF micro-overhead baseline (plan F10 `bef_overhead`, BE-R1..BE-R10).
//!
//! Run release only:
//! `cargo test --release -p mypikpak-desktop --test bef_overhead -- --ignored --nocapture`
//!
//! Only entry points that exist on today's tree are measured; missing Phase
//! 1a/1b entry points are marked TODO with their plan rule IDs.

use mypikpak_core::tasks::{TaskRegistry, TaskScope};
use mypikpak_provider_pikpak::wire::{WireError, map_error};
use mypikpak_storage_sqlite::SqliteTransferStore;
use std::{
    hint::black_box,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

fn nanos_per_iter(best: Duration, iterations: u32) -> f64 {
    best.as_nanos() as f64 / f64::from(iterations)
}

#[test]
#[ignore = "release-profile micro benchmark; run with --release -- --ignored --nocapture"]
fn bef_overhead() {
    println!(
        "bef_overhead profile={} (release required; debug numbers are informational)",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );

    // TODO(BE-R1): domain::http::classify_http(&ErrorSignal, write) does not
    // exist yet (Phase 1a bef-domain). Baseline uses today's provider adapter.
    let wire_error = WireError {
        status: 429,
        code: Some("too_many_requests".into()),
        error_code: None,
        description: Some("rate limited".into()),
    };
    let mut best_map_error = Duration::MAX;
    for _ in 0..5 {
        let started = Instant::now();
        for _ in 0..100_000 {
            black_box(map_error(black_box(&wire_error)));
        }
        best_map_error = best_map_error.min(started.elapsed());
    }
    println!(
        "baseline BE-R1 provider wire::map_error: {:.1} ns/call (TODO BE-R1: replace with domain::http::classify_http budget < 1 us)",
        nanos_per_iter(best_map_error, 100_000)
    );

    // TODO(BE-R2): core::shared::retry::run_retry does not exist yet
    // (Phase 1b bef-core); no baseline retry-executor overhead measured.
    // TODO(BE-R3): desktop::ipc::command::timed_command does not exist yet
    // (Phase 1b bef-ipc); budget wrapper < 5 us is checked once it lands.
    // TODO(BE-R6): desktop::platform::diag::log_event does not exist yet
    // (Phase 1b bef-diag); no baseline log overhead measured.
    // TODO(BE-R7): core::shared::ids and provider_pikpak::platform::clock do
    // not exist yet (Phase 1b); no baseline clock/id overhead measured.
    // TODO(BE-R8): core::shared::sync does not exist yet (Phase 1b bef-core).
    // TODO(BE-R9): domain::http::ClientPolicy and Planes::from_policies /
    // scrape::http::client_from_policy do not exist yet (Phase 1b bef-transport).
    // TODO(BE-R10): domain::limits does not exist yet (Phase 1a bef-domain).

    // TODO(BE-R5): SqliteTransferStore::dispatch(StoreLane::Read, job) does not
    // exist yet (Phase 1b bef-storage). Today's read pool entry is health()
    // through call_read; budget dispatch read lane < 50 us vs direct call is
    // checked once dispatch lands. This measures the current read path only.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("bef-overhead.sqlite3");
    let store = SqliteTransferStore::open(&path).unwrap();
    store.health().unwrap();
    let mut best_health = Duration::MAX;
    for _ in 0..3 {
        let started = Instant::now();
        for _ in 0..2_000 {
            store.health().unwrap();
            black_box(());
        }
        best_health = best_health.min(started.elapsed());
    }
    println!(
        "baseline BE-R5 SqliteTransferStore::health read lane: {:.1} us/call (TODO BE-R5: dispatch read lane adds < 50 us over a direct call)",
        best_health.as_nanos() as f64 / 2_000.0 / 1_000.0
    );
    drop(store);
    drop(directory);

    // BE-R4 (P2R-09): TaskRegistry spawn/shutdown overhead, best-of-5 in release.
    // Budgets: measured 2390 ns/call spawn and 1430 ns/task shutdown, rounded up
    // to max(3x best, 10 us floor).
    const SPAWN_ITERS: u32 = 200;
    const SPAWN_BATCHES: u32 = 5;
    const SPAWN_BUDGET_NS: f64 = 10_000.0;
    const SHUTDOWN_TASKS: usize = 50;
    const SHUTDOWN_BATCHES: u32 = 5;
    const SHUTDOWN_BUDGET_NS: f64 = 10_000.0;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let registry = TaskRegistry::with_runtime(runtime.handle());
    let mut best_spawn = Duration::MAX;
    for _ in 0..SPAWN_BATCHES {
        let started = Instant::now();
        let mut handles = Vec::with_capacity(SPAWN_ITERS as usize);
        for _ in 0..SPAWN_ITERS {
            handles.push(registry.spawn("bef.spawn", TaskScope::Global, async {}));
        }
        let elapsed = started.elapsed();
        runtime.block_on(async {
            for handle in handles {
                handle.await.unwrap();
            }
        });
        best_spawn = best_spawn.min(elapsed);
    }
    let spawn_ns = best_spawn.as_nanos() as f64 / f64::from(SPAWN_ITERS);
    println!(
        "baseline BE-R4 TaskRegistry::spawn Global trivial future awaited: {:.1} ns/call (best-of-{SPAWN_BATCHES}, budget < {:.0} ns)",
        spawn_ns, SPAWN_BUDGET_NS
    );
    assert!(
        spawn_ns < SPAWN_BUDGET_NS,
        "TaskRegistry::spawn exceeds {SPAWN_BUDGET_NS} ns budget: {spawn_ns:.1} ns"
    );

    let shutdown_registry = TaskRegistry::with_runtime(runtime.handle());
    let mut best_shutdown = Duration::MAX;
    for _ in 0..SHUTDOWN_BATCHES {
        let started_count = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::with_capacity(SHUTDOWN_TASKS);
        for _ in 0..SHUTDOWN_TASKS {
            let started_count = Arc::clone(&started_count);
            handles.push(
                shutdown_registry.spawn("bef.shutdown", TaskScope::Global, async move {
                    started_count.fetch_add(1, Ordering::SeqCst);
                    std::future::pending::<()>().await;
                }),
            );
        }
        runtime.block_on(async {
            while started_count.load(Ordering::SeqCst) < SHUTDOWN_TASKS {
                tokio::task::yield_now().await;
            }
        });
        let started = Instant::now();
        runtime.block_on(shutdown_registry.shutdown());
        best_shutdown = best_shutdown.min(started.elapsed());
        for handle in handles {
            handle.abort();
        }
    }
    let shutdown_ns = best_shutdown.as_nanos() as f64 / SHUTDOWN_TASKS as f64;
    println!(
        "baseline BE-R4 TaskRegistry::shutdown {SHUTDOWN_TASKS} registered tasks: {:.1} ns/task (best-of-{SHUTDOWN_BATCHES}, budget < {:.0} ns/task)",
        shutdown_ns, SHUTDOWN_BUDGET_NS
    );
    assert!(
        shutdown_ns < SHUTDOWN_BUDGET_NS,
        "TaskRegistry::shutdown exceeds {SHUTDOWN_BUDGET_NS} ns/task budget: {shutdown_ns:.1} ns"
    );
}

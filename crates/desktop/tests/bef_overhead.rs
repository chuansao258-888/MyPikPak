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

use mypikpak_provider_pikpak::wire::{WireError, map_error};
use mypikpak_storage_sqlite::SqliteTransferStore;
use std::{
    hint::black_box,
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
    // TODO(BE-R4): core::shared::tasks::TaskRegistry does not exist yet
    // (Phase 1b bef-core); no baseline spawn overhead measured.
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
}

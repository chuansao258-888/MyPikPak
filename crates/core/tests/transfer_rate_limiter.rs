#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "transfer_common.rs"]
mod common;

use std::sync::Arc;

use common::TestClock;
use mypikpak_core::transfers::{
    rate::RateLimiter,
    scheduler::Scheduler,
    state::{
        MAX_BURST_BYTES, MIN_BURST_BYTES, candidate_name, item_key, sanitize_segment,
        transition_allowed,
    },
};
use mypikpak_domain::{
    drive::EntryCategory,
    transfers::{TransferId, TransferState},
};
use tokio::{sync::mpsc, task::yield_now};

async fn settle() {
    for _ in 0..8 {
        yield_now().await;
    }
}

#[tokio::test]
async fn zero_rate_grants_immediately_and_zero_request_is_free() {
    let clock = TestClock::manual();
    let limiter = RateLimiter::new(clock.clone(), 0);
    assert_eq!(limiter.acquire(0).await, 0);
    assert_eq!(limiter.acquire(100 * 1024 * 1024).await, 100 * 1024 * 1024);
    assert_eq!(clock.waiter_count(), 0);
}

#[tokio::test]
async fn burst_capacity_is_clamped_between_min_and_max() {
    let clock = TestClock::manual();
    let tiny = RateLimiter::new(clock.clone(), 1);
    assert_eq!(tiny.acquire(1_000_000).await, MIN_BURST_BYTES);

    let huge = RateLimiter::new(clock.clone(), 1024 * 1024 * 1024);
    assert_eq!(huge.acquire(1024 * 1024 * 1024).await, MAX_BURST_BYTES);
    assert_eq!(clock.waiter_count(), 0);
}

#[tokio::test]
async fn refills_linearly_and_grants_waiters_in_fifo_order() {
    let clock = TestClock::manual();
    let limiter = Arc::new(RateLimiter::new(clock.clone(), 65_536));
    assert_eq!(limiter.acquire(65_536).await, 65_536);

    let (tx, mut rx) = mpsc::unbounded_channel();
    for tag in ["first", "second", "third"] {
        let limiter = limiter.clone();
        let tx = tx.clone();
        tokio::spawn(async move {
            let granted = limiter.acquire(32_768).await;
            tx.send((tag, granted)).unwrap();
        });
        settle().await;
    }
    drop(tx);
    assert_eq!(clock.waiter_count(), 1, "only the FIFO head needs a timer");
    assert!(rx.try_recv().is_err());

    for tag in ["first", "second", "third"] {
        clock.advance(500);
        settle().await;
        assert_eq!(rx.recv().await, Some((tag, 32_768)));
    }
    assert!(rx.try_recv().is_err());
    assert_eq!(clock.waiter_count(), 0);
}

#[tokio::test]
async fn low_rate_accumulates_fractional_tokens_across_recalculations() {
    let clock = TestClock::manual();
    let limiter = Arc::new(RateLimiter::new(clock.clone(), 1));
    assert_eq!(limiter.acquire(MIN_BURST_BYTES).await, MIN_BURST_BYTES);
    let pending = tokio::spawn({
        let limiter = limiter.clone();
        async move { limiter.acquire(1).await }
    });
    settle().await;
    for _ in 0..999 {
        clock.advance(1);
        limiter.set_rate(1);
    }
    settle().await;
    assert!(!pending.is_finished());
    clock.advance(1);
    assert_eq!(pending.await.unwrap(), 1);
}

#[tokio::test]
async fn set_rate_to_zero_releases_waiters_without_clock_advance() {
    let clock = TestClock::manual();
    let limiter = Arc::new(RateLimiter::new(clock.clone(), 65_536));
    assert_eq!(limiter.acquire(65_536).await, 65_536);

    let waiter = limiter.clone();
    let pending = tokio::spawn(async move { waiter.acquire(1_000_000).await });
    settle().await;
    assert!(!pending.is_finished());

    limiter.set_rate(0);
    assert_eq!(pending.await.unwrap(), 1_000_000);
}

#[tokio::test]
async fn set_rate_recomputes_wait_deadline_from_the_new_rate() {
    let clock = TestClock::manual();
    let limiter = Arc::new(RateLimiter::new(clock.clone(), 65_536));
    assert_eq!(limiter.acquire(65_536).await, 65_536);

    let waiter = limiter.clone();
    let pending = tokio::spawn(async move { waiter.acquire(65_536).await });
    settle().await;
    assert_eq!(clock.waiter_count(), 1);

    limiter.set_rate(655_360);
    settle().await;
    assert!(!pending.is_finished());
    clock.advance(100);
    assert_eq!(pending.await.unwrap(), 65_536);
}

#[tokio::test]
async fn dropped_waiter_is_cancelled_without_consuming_tokens() {
    let clock = TestClock::manual();
    let limiter = Arc::new(RateLimiter::new(clock.clone(), 65_536));
    assert_eq!(limiter.acquire(65_536).await, 65_536);

    let cancelled = limiter.clone();
    let pending = tokio::spawn(async move { cancelled.acquire(32_768).await });
    settle().await;
    assert_eq!(clock.waiter_count(), 1);
    pending.abort();
    settle().await;

    let waiter = limiter.clone();
    let next = tokio::spawn(async move { waiter.acquire(65_536).await });
    settle().await;
    clock.advance(1_000);
    assert_eq!(next.await.unwrap(), 65_536);
}

#[tokio::test]
async fn service_rate_change_throttles_a_running_download() {
    let clock = TestClock::manual();
    let f = common::Fixture::build(true, true, clock.clone(), 65_536);
    let session = f.login("A").await;
    f.remote
        .add_file("e1", "video.bin", EntryCategory::Video, 262_144);
    let outcome = f.enqueue(&session, "req-1", &["e1"]).await.unwrap();
    let id = &outcome.accepted_transfer_ids[0];

    for _ in 0..40 {
        clock.advance(250);
        settle().await;
        let snapshot = f.service.snapshot(&session).await.unwrap();
        if common::view_of(&snapshot, id).transferred_bytes >= 65_536 {
            break;
        }
    }
    let snapshot = f.service.snapshot(&session).await.unwrap();
    let before = common::view_of(&snapshot, id).transferred_bytes;
    assert!((65_536..262_144).contains(&before));

    f.service.set_download_rate(0);
    f.wait_state(&session, id, TransferState::Completed).await;
    assert_eq!(f.remote.open_count(), 1);
}

#[test]
fn scheduler_enforces_fifo_dedup_and_the_active_slot_budget() {
    let mut scheduler = Scheduler::new(3);
    for id in ["a", "b", "a", "c", "d"] {
        scheduler.enqueue(TransferId(id.into()));
    }
    assert_eq!(scheduler.queued_count(), 4);
    assert!(scheduler.remove_queued(&TransferId("c".into())));
    assert!(!scheduler.remove_queued(&TransferId("c".into())));
    assert_eq!(scheduler.take_next(), Some(TransferId("a".into())));
    assert_eq!(scheduler.take_next(), Some(TransferId("b".into())));
    assert_eq!(scheduler.take_next(), Some(TransferId("d".into())));
    assert_eq!(scheduler.take_next(), None);
    assert_eq!(scheduler.active_count(), 3);
    scheduler.enqueue(TransferId("e".into()));
    assert_eq!(scheduler.take_next(), None);
    scheduler.release_slot(&TransferId("a".into()));
    assert_eq!(scheduler.take_next(), Some(TransferId("e".into())));
}

#[test]
fn state_transitions_match_the_seven_state_machine() {
    use TransferState::*;
    for (from, to) in [
        (Queued, Running),
        (Queued, Paused),
        (Queued, Removed),
        (Running, Pausing),
        (Running, Completed),
        (Running, Failed),
        (Pausing, Paused),
        (Pausing, Completed),
        (Pausing, Failed),
        (Pausing, Removed),
        (Paused, Queued),
        (Paused, Removed),
        (Failed, Queued),
        (Failed, Removed),
        (Completed, Removed),
    ] {
        assert!(transition_allowed(from, to), "{from:?} -> {to:?}");
    }
    for (from, to) in [
        (Running, Paused),
        (Running, Removed),
        (Running, Queued),
        (Paused, Running),
        (Paused, Completed),
        (Failed, Completed),
        (Completed, Queued),
        (Completed, Running),
        (Removed, Queued),
        (Removed, Running),
        (Queued, Completed),
    ] {
        assert!(!transition_allowed(from, to), "{from:?} -> {to:?}");
    }
}

#[test]
fn disk_names_are_sanitized_reserved_names_rejected_and_candidates_numbered() {
    assert_eq!(
        sanitize_segment("a<d>e:f\"g|h?i*.bin"),
        Some("a_d_e_f_g_h_i_.bin".into())
    );
    assert_eq!(sanitize_segment("tail. "), Some("tail".into()));
    for bad in [
        "",
        ".",
        "..",
        "CON",
        "con.txt",
        "NUL",
        "Com1",
        "LPT9",
        "COM¹.txt",
        "CONIN$",
        "a/b",
        "a\\b",
        "a\nb",
    ] {
        assert_eq!(sanitize_segment(bad), None, "{bad}");
    }
    assert_eq!(sanitize_segment(&"界".repeat(200)), Some("界".repeat(200)));
    assert_eq!(sanitize_segment(&"界".repeat(201)), None);

    assert_eq!(candidate_name("video.bin", 0), "video.bin");
    assert_eq!(candidate_name("video.bin", 1), "video(1).bin");
    assert_eq!(candidate_name("archive.tar.gz", 2), "archive.tar(2).gz");
    assert_eq!(candidate_name("README", 3), "README(3)");
    assert_eq!(candidate_name(".env", 1), ".env(1)");

    assert_eq!(item_key("entry-1", "旅行/海岸"), "entry-1\u{1f}旅行/海岸");
}

#[tokio::test]
async fn retry_policy_protocol_transfer_rate_acquire() {
    // Protocol parity: a waiter sleeps until the token deficit clears at the
    // configured rate; the loop rechecks budget and the wait seam stays intact.
    let clock = TestClock::manual();
    let limiter = Arc::new(RateLimiter::new(clock.clone(), 1_000));
    assert_eq!(limiter.acquire(MIN_BURST_BYTES).await, MIN_BURST_BYTES);
    let waiter = limiter.clone();
    let pending = tokio::spawn(async move { waiter.acquire(1_000).await });
    settle().await;
    assert_eq!(clock.waiter_count(), 1);
    clock.advance(999);
    settle().await;
    assert!(!pending.is_finished());
    clock.advance(1);
    assert_eq!(pending.await.unwrap(), 1_000);
    assert_eq!(clock.waiter_count(), 0);
}

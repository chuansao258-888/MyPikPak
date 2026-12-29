#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::time::Duration;

use mypikpak_core::transfers::scheduler::{Scheduler, TransferKind};
use mypikpak_domain::transfers::TransferId;

fn id(value: &str) -> TransferId {
    TransferId(value.to_owned())
}

#[test]
fn lc105_a_download_starts_while_all_upload_slots_are_taken() {
    let mut scheduler = Scheduler::new(1);
    scheduler.enqueue_kind(id("u1"), TransferKind::Upload);
    scheduler.enqueue_kind(id("u2"), TransferKind::Upload);
    scheduler.enqueue_kind(id("d1"), TransferKind::Download);
    assert_eq!(scheduler.take_next(), Some(id("u1")));
    assert_eq!(scheduler.take_next(), Some(id("d1")));
    assert_eq!(scheduler.queued_count(), 1);
    assert_eq!(scheduler.active_count(), 2);
}

#[test]
fn lc105_an_upload_starts_while_all_download_slots_are_taken() {
    let mut scheduler = Scheduler::new(1);
    scheduler.enqueue_kind(id("d1"), TransferKind::Download);
    scheduler.enqueue_kind(id("d2"), TransferKind::Download);
    scheduler.enqueue_kind(id("u1"), TransferKind::Upload);
    assert_eq!(scheduler.take_next(), Some(id("d1")));
    assert_eq!(scheduler.take_next(), Some(id("u1")));
    assert_eq!(scheduler.queued_count(), 1);
    assert_eq!(scheduler.active_count(), 2);
}

#[test]
fn lc105_a_second_release_frees_nothing() {
    let mut scheduler = Scheduler::new(2);
    scheduler.enqueue(id("a"));
    scheduler.enqueue(id("b"));
    scheduler.take_next();
    scheduler.take_next();
    scheduler.release_slot(&id("a"));
    scheduler.release_slot(&id("a"));
    assert_eq!(scheduler.active_count(), 1);
    scheduler.set_max_active(TransferKind::Download, 1);
    scheduler.enqueue(id("c"));
    assert_eq!(scheduler.take_next(), None);
}

#[test]
fn lc105_a_smaller_number_stops_no_running_transfer() {
    let mut scheduler = Scheduler::new(3);
    for name in ["a", "b", "c", "d"] {
        scheduler.enqueue(id(name));
    }
    for _ in 0..3 {
        assert!(scheduler.take_next().is_some());
    }
    scheduler.set_max_active(TransferKind::Download, 1);
    assert_eq!(scheduler.active_count(), 3);
    for name in ["a", "b"] {
        scheduler.release_slot(&id(name));
        assert_eq!(scheduler.take_next(), None);
    }
    scheduler.release_slot(&id("c"));
    assert_eq!(scheduler.take_next(), Some(id("d")));
}

async fn elapsed_for_slots(slots: usize) -> Duration {
    use tokio::{
        sync::mpsc,
        time::{Instant, sleep},
    };
    let start = Instant::now();
    let mut scheduler = Scheduler::new(slots);
    for n in 0..600 {
        scheduler.enqueue_kind(id(&n.to_string()), TransferKind::Upload);
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut completed = 0;
    while completed < 600 {
        while let Some(id) = scheduler.take_next() {
            let tx = tx.clone();
            tokio::spawn(async move {
                for ms in [150, 75, 300, 20] {
                    sleep(Duration::from_millis(ms)).await;
                }
                tx.send(id).unwrap();
            });
        }
        let done = rx.recv().await.unwrap();
        scheduler.release_slot(&done);
        completed += 1;
    }
    start.elapsed()
}

#[tokio::test(start_paused = true)]
async fn lc105_ten_slots_are_faster_than_three() {
    let three = elapsed_for_slots(3).await;
    let ten = elapsed_for_slots(10).await;
    assert!(three.as_millis() * 10 >= ten.as_millis() * 28);
}

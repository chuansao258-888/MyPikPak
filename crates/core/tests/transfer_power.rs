#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "transfer_common.rs"]
mod common;

use std::time::Duration;

use common::Fixture;
use mypikpak_core::transfers::ControlAction;
use mypikpak_domain::{drive::EntryCategory, transfers::TransferState};
use tokio::sync::watch;

async fn next_power_state(rx: &mut watch::Receiver<bool>) -> bool {
    tokio::time::timeout(Duration::from_secs(5), rx.changed())
        .await
        .expect("timed out waiting for power signal change")
        .expect("power watch closed unexpectedly");
    *rx.borrow_and_update()
}

#[tokio::test]
async fn power_signal_tracks_running_transfers_across_pause_complete_logout_and_drop() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "movie-a.mp4", EntryCategory::Video, 200_000);
    f.remote
        .add_file("e2", "movie-b.mp4", EntryCategory::Video, 200_000);
    f.remote
        .gate_after_bytes
        .store(65_536, std::sync::atomic::Ordering::Relaxed);
    let (entered_a, release_a) = f.remote.gate_first_chunk();

    let mut rx = f.service.observe_power();
    assert!(!*rx.borrow_and_update());

    let session = f.login("synthetic-a").await;
    let id1 = f
        .enqueue(&session, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    tokio::time::timeout(Duration::from_secs(5), entered_a)
        .await
        .expect("first chunk gate timed out")
        .unwrap();
    assert!(next_power_state(&mut rx).await);

    // Enqueuing a second running task must not emit a duplicate `true`.
    let (entered_b, release_b) = f.remote.gate_first_chunk();
    let id2 = f
        .enqueue(&session, "req-2", &["e2"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    tokio::time::timeout(Duration::from_secs(5), entered_b)
        .await
        .expect("second chunk gate timed out")
        .unwrap();
    assert!(!rx.has_changed().unwrap());

    // Pausing both tasks transitions the power signal back to false.
    f.control(&session, ControlAction::Pause, &[id1.clone(), id2.clone()])
        .await
        .unwrap();
    drop(release_a);
    drop(release_b);
    f.wait_state(&session, &id1, TransferState::Paused).await;
    f.wait_state(&session, &id2, TransferState::Paused).await;
    assert!(!next_power_state(&mut rx).await);

    // Resuming one task and letting it complete transitions true -> false.
    let (entered_resume, release_resume) = f.remote.gate_first_chunk();
    f.control(&session, ControlAction::Resume, std::slice::from_ref(&id1))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), entered_resume)
        .await
        .expect("resume chunk gate timed out")
        .unwrap();
    assert!(next_power_state(&mut rx).await);
    f.remote
        .gate_after_bytes
        .store(u64::MAX, std::sync::atomic::Ordering::Relaxed);
    let _ = release_resume.send(());
    f.wait_state(&session, &id1, TransferState::Completed).await;
    assert!(!next_power_state(&mut rx).await);

    // Logout while a task is running clears active transfers and emits false.
    f.remote
        .add_file("e3", "movie-c.mp4", EntryCategory::Video, 200_000);
    f.remote
        .gate_after_bytes
        .store(65_536, std::sync::atomic::Ordering::Relaxed);
    let (entered_c, release_c) = f.remote.gate_first_chunk();
    f.enqueue(&session, "req-3", &["e3"]).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), entered_c)
        .await
        .expect("logout chunk gate timed out")
        .unwrap();
    assert!(next_power_state(&mut rx).await);

    f.logout(&session).await;
    drop(release_c);
    assert!(!next_power_state(&mut rx).await);

    // Dropping the service resets power signal to false before closing the watch.
    let session2 = f.login("synthetic-a").await;
    let (entered_d, _release_d) = f.remote.gate_first_chunk();
    f.remote
        .add_file("e4", "movie-d.mp4", EntryCategory::Video, 200_000);
    f.enqueue(&session2, "req-4", &["e4"]).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), entered_d)
        .await
        .expect("drop chunk gate timed out")
        .unwrap();
    assert!(next_power_state(&mut rx).await);

    drop(f);
    assert!(!next_power_state(&mut rx).await);
}

#[tokio::test]
async fn set_max_concurrent_raise_admits_queued_and_lower_stops_new_admissions() {
    let f = Fixture::new();
    for id in ["e1", "e2", "e3", "e4", "e5"] {
        f.remote
            .add_file(id, &format!("{id}.bin"), EntryCategory::Other, 200_000);
    }
    f.remote
        .gate_after_bytes
        .store(65_536, std::sync::atomic::Ordering::Relaxed);

    let session = f.login("synthetic-a").await;
    f.service.set_max_concurrent(1).await.unwrap();

    let (entered_1, release_1) = f.remote.gate_first_chunk();
    f.enqueue(&session, "req-1", &["e1", "e2", "e3"])
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), entered_1)
        .await
        .expect("task 1 timed out")
        .unwrap();
    assert_eq!(f.service.queue_counts(), (2, 1));

    // Raising to 2 immediately admits 1 queued task.
    let (entered_2, release_2) = f.remote.gate_first_chunk();
    f.service.set_max_concurrent(2).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), entered_2)
        .await
        .expect("task 2 timed out")
        .unwrap();
    assert_eq!(f.service.queue_counts(), (1, 2));

    // Lowering to 1 keeps both running tasks alive, only stops new admissions.
    f.service.set_max_concurrent(1).await.unwrap();
    assert_eq!(f.service.queue_counts(), (1, 2));

    let e4_id = f
        .enqueue(&session, "req-2", &["e4"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    assert_eq!(f.service.queue_counts(), (2, 2));

    // Complete task 1 -> active drops from 2 to 1; since max is 1, queued task is NOT admitted yet.
    f.remote
        .gate_after_bytes
        .store(u64::MAX, std::sync::atomic::Ordering::Relaxed);
    let _ = release_1.send(());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(f.service.queue_counts(), (2, 1));

    // Complete task 2 -> active drops to 0, so queued tasks drain and complete.
    let _ = release_2.send(());
    f.wait_state(&session, &e4_id, TransferState::Completed)
        .await;
    assert_eq!(f.service.queue_counts(), (0, 0));
}

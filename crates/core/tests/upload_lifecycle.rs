#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod upload_common;

use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::transfers::{
    ControlAction, ports::UploadPlan, scheduler::TransferKind, state::UPLOAD_AUTO_RETRY_DELAY_MS,
};
use mypikpak_domain::{error::DomainError, transfers::TransferState};
use upload_common::{UploadFixture, id, wait_state};

#[tokio::test]
async fn instant_whole_and_multipart_follow_distinct_plans() {
    for (plan, parts) in [
        (UploadPlan::InstantHit, vec![]),
        (UploadPlan::Whole, vec![]),
        (UploadPlan::Parts { part_bytes: 2 }, vec![0, 2, 4]),
    ] {
        let fixture = UploadFixture::new(plan).await;
        let mut stream = fixture.subscribe().await;
        let task = id(&fixture.admit("write", &["one"]).await.unwrap());
        let complete = wait_state(&mut stream, &task, TransferState::Completed).await;
        assert_eq!(
            (complete.name.as_str(), complete.transferred_bytes),
            ("remote.bin", 6)
        );
        assert_eq!(*fixture.provider.offsets.lock().unwrap(), parts);
        assert_eq!(fixture.provider.submissions.load(Relaxed), 1);
    }
}

#[tokio::test]
async fn pause_waits_for_current_part_and_resume_uses_only_the_live_checkpoint() {
    let fixture = UploadFixture::new(UploadPlan::Parts { part_bytes: 2 }).await;
    let mut stream = fixture.subscribe().await;
    let (entered, release) = fixture.provider.gate_part();
    let task = id(&fixture.admit("write", &["one"]).await.unwrap());
    entered.await.unwrap();
    assert_eq!(fixture.control(&task, ControlAction::Pause).await, 0);
    assert_eq!(fixture.control(&task, ControlAction::Pause).await, 1);
    wait_state(&mut stream, &task, TransferState::Pausing).await;
    release.send(()).unwrap();
    let paused = wait_state(&mut stream, &task, TransferState::Paused).await;
    assert_eq!(paused.transferred_bytes, 2);
    *fixture.provider.reject_part.lock().unwrap() = Some(DomainError::CheckpointRejected);
    assert_eq!(fixture.control(&task, ControlAction::Resume).await, 0);
    let failed = wait_state(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("checkpoint_rejected"));
    assert_eq!(*fixture.provider.offsets.lock().unwrap(), [0, 2]);
    fixture.control(&task, ControlAction::Retry).await;
    wait_state(&mut stream, &task, TransferState::Completed).await;
    assert_eq!(*fixture.provider.offsets.lock().unwrap(), [0, 2, 0, 2, 4]);
}

#[tokio::test]
async fn uploads_fill_their_own_slots_cancel_is_local_and_reopen_probes_again() {
    let mut fixture = UploadFixture::new(UploadPlan::Parts { part_bytes: 2 }).await;
    fixture
        .service
        .set_max_concurrent_for(TransferKind::Upload, 2)
        .await
        .unwrap();
    let mut stream = fixture.subscribe().await;
    let (download_entered, download_release) = fixture.gate_download();
    fixture.download("download").await.unwrap();
    download_entered.await.unwrap();
    // TRF-S01: the download takes no upload slot. Two uploads fill theirs, the third must queue.
    let (entered, release) = fixture.provider.gate_part();
    let first = id(&fixture.admit("first", &["one"]).await.unwrap());
    entered.await.unwrap();
    let (second_entered, second_release) = fixture.provider.gate_part();
    let second = id(&fixture.admit("second", &["two"]).await.unwrap());
    second_entered.await.unwrap();
    let third = id(&fixture.admit("third", &["three"]).await.unwrap());
    wait_state(&mut stream, &third, TransferState::Queued).await;
    assert_eq!(fixture.service.queue_counts(), (1, 3));
    assert_eq!(fixture.control(&third, ControlAction::Cancel).await, 0);
    assert!(
        fixture
            .service
            .snapshot(&fixture.sid)
            .await
            .unwrap()
            .tasks
            .iter()
            .all(|task| task.transfer_id != third)
    );
    assert_eq!(fixture.provider.offsets.lock().unwrap().len(), 2);
    fixture.control(&first, ControlAction::Pause).await;
    release.send(()).unwrap();
    wait_state(&mut stream, &first, TransferState::Paused).await;
    second_release.send(()).unwrap();
    wait_state(&mut stream, &second, TransferState::Completed).await;
    download_release.send(()).unwrap();
    let before = fixture.provider.probes.load(Relaxed);
    fixture.reopen();
    let mut reopened = fixture.subscribe().await;
    let paused = wait_state(&mut reopened, &first, TransferState::Paused).await;
    assert!(paused.upload.unwrap().source_reverify_required);
    fixture.control(&first, ControlAction::Resume).await;
    wait_state(&mut reopened, &first, TransferState::Completed).await;
    assert!(fixture.provider.probes.load(Relaxed) > before);
    fixture
        .service
        .remove(&fixture.sid, vec![first], false)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_retryable_part_error_does_not_replay_the_accepted_part() {
    let fixture = UploadFixture::new(UploadPlan::Parts { part_bytes: 2 }).await;
    *fixture.provider.reject_part.lock().unwrap() = Some(DomainError::NetworkFailed);
    let mut stream = fixture.subscribe().await;
    let task = id(&fixture.admit("retryable", &["one"]).await.unwrap());
    assert_eq!(
        wait_state(&mut stream, &task, TransferState::Failed)
            .await
            .transferred_bytes,
        2
    );
    assert_eq!(fixture.control(&task, ControlAction::Retry).await, 0);
    wait_state(&mut stream, &task, TransferState::Completed).await;
    assert_eq!(*fixture.provider.offsets.lock().unwrap(), [0, 2, 2, 4]);
}

#[tokio::test]
async fn source_change_between_parts_stops_before_the_next_part() {
    let fixture = UploadFixture::new(UploadPlan::Parts { part_bytes: 2 }).await;
    let mut stream = fixture.subscribe().await;
    let (entered, release) = fixture.provider.gate_part();
    let task = id(&fixture.admit("write", &["one"]).await.unwrap());
    entered.await.unwrap();
    fixture.source.changed.store(true, Relaxed);
    release.send(()).unwrap();
    let failed = wait_state(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("source_changed"));
    assert_eq!(*fixture.provider.offsets.lock().unwrap(), [0]);
}

/// SPC-F6/B01: the three quota refusals may be retried by the user and are
/// never retried automatically.
#[tokio::test(start_paused = true)]
async fn spc_b01_quota_refusals_are_retried_by_the_user_only() {
    for (error, code) in [
        (DomainError::DriveSpaceFull, "drive_space_full"),
        (DomainError::TrafficQuotaReached, "traffic_quota_reached"),
        (DomainError::DailyTaskLimit, "daily_task_limit"),
    ] {
        let fixture = UploadFixture::new(UploadPlan::Whole).await;
        *fixture.provider.probe_error.lock().unwrap() = Some(error);
        let mut stream = fixture.subscribe().await;
        let task = id(&fixture.admit("quota", &["one"]).await.unwrap());
        let failed = wait_state(&mut stream, &task, TransferState::Failed).await;
        assert_eq!(failed.error_code.as_deref(), Some(code));
        tokio::time::advance(std::time::Duration::from_millis(
            UPLOAD_AUTO_RETRY_DELAY_MS[0] + 1,
        ))
        .await;
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            fixture.provider.probes.load(Relaxed),
            1,
            "{code} no auto retry"
        );
        let snapshot = fixture.service.snapshot(&fixture.sid).await.unwrap();
        let row = snapshot
            .tasks
            .iter()
            .find(|view| view.transfer_id == task)
            .expect("the failed row stays");
        assert_eq!(row.state, TransferState::Failed, "{code} stays failed");
        assert_eq!(fixture.control(&task, ControlAction::Retry).await, 0);
        wait_state(&mut stream, &task, TransferState::Completed).await;
    }
}

#[tokio::test]
async fn changed_source_never_sends_bytes_and_cannot_be_retried() {
    let fixture = UploadFixture::new(UploadPlan::Parts { part_bytes: 2 }).await;
    fixture.source.changed.store(true, Relaxed);
    let mut stream = fixture.subscribe().await;
    let task = id(&fixture.admit("write", &["one"]).await.unwrap());
    assert_eq!(
        wait_state(&mut stream, &task, TransferState::Failed)
            .await
            .error_code
            .as_deref(),
        Some("source_changed")
    );
    assert_eq!(fixture.provider.probes.load(Relaxed), 0);
    assert!(fixture.provider.offsets.lock().unwrap().is_empty());
    assert_eq!(fixture.control(&task, ControlAction::Retry).await, 1);
}

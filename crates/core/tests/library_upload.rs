#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "trf_common/mod.rs"]
mod trf_common;
use mypikpak_core::transfers::{ControlAction, UploadCompletionObserver};
use mypikpak_domain::{drive::EntryId, library::UploadOutcome, session::AccountScope};
use std::sync::{Arc, Mutex};
use trf_common::{Env, RecoveryRemote, Server, plan_parts};
#[derive(Default)]
struct Recorder(Mutex<Vec<(String, UploadOutcome)>>);
impl UploadCompletionObserver for Recorder {
    fn upload_completed(&self, _: &AccountScope, _: Option<&EntryId>) {}
    fn upload_settled(&self, _: &AccountScope, id: &str, outcome: &UploadOutcome) {
        self.0.lock().unwrap().push((id.into(), outcome.clone()));
    }
}
#[tokio::test(start_paused = true)]
async fn lib_b09_upload_outcome_failed_and_cancelled() {
    for cancel in [true, false] {
        let env = Env::new(trf_common::SIZE).await;
        let remote = RecoveryRemote::new(
            Server::new(),
            env.store.clone(),
            env.clock.clone(),
            plan_parts(),
            !cancel,
        );
        let recorder = Arc::new(Recorder::default());
        env.set_observer(Some(recorder.clone()));
        let service = env.attach(remote.clone());
        let (_, mut notices) = service.observe_terminal().await.unwrap();
        let request = "lib:test:upload:1";
        let expected = if cancel {
            let (entered, release) = remote.gate_part();
            let task = env.admit(&service, request).await;
            tokio::time::timeout(std::time::Duration::from_secs(10), entered)
                .await
                .unwrap()
                .unwrap();
            env.control(&service, ControlAction::Cancel, &task).await;
            drop(release);
            UploadOutcome::Cancelled
        } else {
            remote.drop_part_numbers.lock().unwrap().insert(2);
            env.admit(&service, request).await;
            UploadOutcome::Failed {
                code: "network_failed".into(),
            }
        };
        for _ in 0..1000 {
            if !recorder.0.lock().unwrap().is_empty() {
                break;
            }
            trf_common::tick(100).await;
        }
        assert_eq!(
            recorder.0.lock().unwrap().first(),
            Some(&(request.into(), expected.clone()))
        );
        assert_eq!(
            service
                .await_upload_outcome(&trf_common::ACCOUNT.into(), request)
                .await
                .unwrap(),
            expected
        );
        assert_eq!(
            service
                .upload_outcome(&trf_common::ACCOUNT.into(), request)
                .unwrap(),
            expected
        );
        assert!(notices.try_recv().is_err());
        assert!(service.observe_terminal().await.unwrap().0.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn lc104_files_of_the_library_send_no_notification() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let service = env.attach(remote);
    let (_, mut notices) = service.observe_terminal().await.unwrap();
    let id = env.admit(&service, "lib:test:upload:1").await;
    let mut completed = false;
    for _ in 0..1000 {
        let snapshot = service.snapshot(&env.sid).await.unwrap();
        if snapshot.tasks.iter().any(|task| {
            task.transfer_id == id
                && task.state == mypikpak_domain::transfers::TransferState::Completed
        }) {
            completed = true;
            break;
        }
        trf_common::tick(100).await;
    }
    assert!(completed, "the transfer row reaches completion");
    assert!(matches!(
        service
            .upload_outcome(&trf_common::ACCOUNT.into(), "lib:test:upload:1")
            .unwrap(),
        UploadOutcome::Completed { .. }
    ));
    assert!(notices.try_recv().is_err());
    let (baseline, _) = service.observe_terminal().await.unwrap();
    assert!(baseline.is_empty());
}

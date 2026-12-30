#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-U06 (UPL-FIX I-07/I-08, UPL-PR-2): the engine notifies the upload
//! completion slot on a `Completed` settle only, and the slot follows the
//! session (empty after logout).

#[path = "trf_common/mod.rs"]
mod trf_common;

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mypikpak_core::drive::{DriveFuture, DriveRemote};
use mypikpak_core::transfers::{
    ControlAction, TransferEvent, TransferUpdate, UploadCompletionObserver, UploadCompletionSlot,
    UploadInput,
};
use mypikpak_domain::drive::{
    DriveEntry, DriveEntryDetail, DriveListQuery, DrivePage, EntryCategory, EntryId,
};
use mypikpak_domain::transfers::{SourceGrantId, TransferId, TransferState};
use mypikpak_domain::{drive::EntryKind, session::AccountScope};
use trf_common::{Env, RecoveryRemote, Server, plan_instant, plan_parts, wait_state};

#[derive(Default)]
struct Recorder {
    calls: Mutex<Vec<(AccountScope, Option<String>)>>,
    job_ended_calls: Mutex<Vec<(AccountScope, Option<String>)>>,
    completed_view_seen: AtomicBool,
    view_seen_at_call: AtomicBool,
}

impl UploadCompletionObserver for Recorder {
    fn upload_completed(&self, account: &AccountScope, target_folder: Option<&EntryId>) {
        // TRF-U06: at notify time the Completed view must not have reached a
        // subscriber yet.
        self.view_seen_at_call
            .store(self.completed_view_seen.load(Relaxed), Relaxed);
        self.calls
            .lock()
            .unwrap()
            .push((account.clone(), target_folder.map(|id| id.0.clone())));
    }

    fn upload_job_ended(&self, account: &AccountScope, target_folder: Option<&EntryId>) {
        self.job_ended_calls
            .lock()
            .unwrap()
            .push((account.clone(), target_folder.map(|id| id.0.clone())));
    }
}

/// Answers the admission's target-label lookup.
struct LabelDrive;

impl DriveRemote for LabelDrive {
    fn list_directory<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async {
            Ok(DrivePage {
                items: Vec::new(),
                next_cursor: None,
            })
        })
    }

    fn get_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        let id = id.clone();
        Box::pin(async move {
            Ok(DriveEntryDetail {
                entry: DriveEntry {
                    width: None,
                    height: None,
                    id,
                    name: "target".into(),
                    kind: EntryKind::Folder,
                    category: EntryCategory::Folder,
                    size_bytes: None,
                    content_hash: None,
                    modified_at: None,
                    created_at: None,
                    starred: false,
                },
                location_path: Vec::new(),
                created_at: None,
                folder_stats: None,
                add_source: None,
                source_link: None,
            })
        })
    }
}

async fn wait_removed(stream: &mut tokio::sync::mpsc::Receiver<TransferEvent>, id: &TransferId) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match stream.recv().await.expect("open projection") {
                TransferEvent::Delta {
                    update: TransferUpdate::Removed(removed),
                    ..
                } if &removed == id => return,
                _ => {}
            }
        }
    })
    .await
    .expect("the upload did not settle as Removed");
}

#[tokio::test]
async fn upl_i07_completion_observer_called_before_completed_view() {
    // Completed: exactly one notify with the record's account and target,
    // before the Completed view reaches subscribers.
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server,
        env.store.clone(),
        env.clock.clone(),
        plan_instant(),
        false,
    );
    let recorder = Arc::new(Recorder::default());
    env.set_observer(Some(
        Arc::clone(&recorder) as Arc<dyn UploadCompletionObserver>
    ));
    let drive = env.label_drive(Some(Arc::new(LabelDrive)));
    let service = env.attach_with_drive(remote, drive);
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let target = EntryId("upl-target".into());
    let admission = service
        .enqueue_upload(
            &env.sid,
            UploadInput {
                request_id: "req-i07-observer".into(),
                grants: vec![SourceGrantId("g1".into())],
                target: Some(target.clone()),
            },
        )
        .await
        .expect("upload admission");
    let task = admission.items[0]
        .upload_id
        .clone()
        .map(|id| TransferId(id.0))
        .expect("accepted upload id");
    wait_state(&mut stream, &task, TransferState::Completed).await;
    recorder.completed_view_seen.store(true, Relaxed);
    // Give a hypothetical post-emit notify task a chance to have run.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let calls = recorder.calls.lock().unwrap().clone();
    assert_eq!(
        calls,
        vec![(trf_common::ACCOUNT.to_owned(), Some("upl-target".into()))],
        "one notify with the record's account and target"
    );
    assert!(
        !recorder.view_seen_at_call.load(Relaxed),
        "TRF-U06: the observer is notified before the Completed view is emitted"
    );

    // Removed (cancel-pending settle): no notify.
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let recorder = Arc::new(Recorder::default());
    env.set_observer(Some(
        Arc::clone(&recorder) as Arc<dyn UploadCompletionObserver>
    ));
    let service = env.attach(remote.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let task = env.admit(&service, "req-i07-removed").await;
    entered.await.unwrap();
    env.control(&service, ControlAction::Cancel, &task).await;
    env.control(&service, ControlAction::Cancel, &task).await;
    drop(release);
    wait_removed(&mut stream, &task).await;
    assert!(
        recorder.calls.lock().unwrap().is_empty(),
        "a cancel-pending settle is Removed, not Completed"
    );
}

/// Failed: no notify. Paused virtual time: the TRF-U05 part backoff
/// (1..16 s) runs instantly, like the converted TRF-U04 tests.
#[tokio::test(start_paused = true)]
async fn upl_i07_failed_settle_does_not_notify() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        true,
    );
    remote.drop_part_numbers.lock().unwrap().insert(2);
    let recorder = Arc::new(Recorder::default());
    env.set_observer(Some(
        Arc::clone(&recorder) as Arc<dyn UploadCompletionObserver>
    ));
    let service = env.attach(remote);
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-i07-failed").await;
    let failed = trf_common::wait_state_long(&mut stream, &task, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("network_failed"));
    assert!(
        recorder.calls.lock().unwrap().is_empty(),
        "a Failed settle does not notify"
    );
}

#[test]
fn upl_pr2_slot_cleared_on_logout_notify_is_noop() {
    let slot = Arc::new(UploadCompletionSlot::new());
    // UPL-PR-2: an empty slot (no session selected) is a silent no-op.
    slot.notify(&trf_common::ACCOUNT.to_owned(), None);
    let recorder = Arc::new(Recorder::default());
    slot.set(Some(
        Arc::clone(&recorder) as Arc<dyn UploadCompletionObserver>
    ));
    slot.notify(&trf_common::ACCOUNT.to_owned(), Some(&EntryId("f1".into())));
    assert_eq!(recorder.calls.lock().unwrap().len(), 1);
    // Logout / session clear empties the slot; later notifies change nothing.
    slot.set(None);
    slot.notify(&trf_common::ACCOUNT.to_owned(), None);
    assert_eq!(recorder.calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn lc144_library_subtitle_upload_calls_job_ended_normal_calls_completed() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_instant(),
        false,
    );
    let recorder = Arc::new(Recorder::default());
    env.set_observer(Some(
        Arc::clone(&recorder) as Arc<dyn UploadCompletionObserver>
    ));
    let drive = env.label_drive(Some(Arc::new(LabelDrive)));
    let service = env.attach_with_drive(remote, drive);
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let target = EntryId("sub-target".into());

    let sub_admission = service
        .enqueue_upload(
            &env.sid,
            UploadInput {
                request_id: "lib:sub:lc144-1".into(),
                grants: vec![SourceGrantId("g1".into())],
                target: Some(target.clone()),
            },
        )
        .await
        .expect("subtitle upload admission");
    let sub_task = sub_admission.items[0]
        .upload_id
        .clone()
        .map(|id| TransferId(id.0))
        .expect("accepted subtitle upload id");
    wait_state(&mut stream, &sub_task, TransferState::Completed).await;
    assert_eq!(
        recorder.job_ended_calls.lock().unwrap().clone(),
        vec![(trf_common::ACCOUNT.to_owned(), Some("sub-target".into()))],
        "lib:sub: upload must reach upload_job_ended"
    );
    assert!(
        recorder.calls.lock().unwrap().is_empty(),
        "lib:sub: upload must not call upload_completed"
    );

    let normal_admission = service
        .enqueue_upload(
            &env.sid,
            UploadInput {
                request_id: "req-normal-lc144".into(),
                grants: vec![SourceGrantId("g1".into())],
                target: Some(target),
            },
        )
        .await
        .expect("normal upload admission");
    let normal_task = normal_admission.items[0]
        .upload_id
        .clone()
        .map(|id| TransferId(id.0))
        .expect("accepted normal upload id");
    wait_state(&mut stream, &normal_task, TransferState::Completed).await;
    assert_eq!(
        recorder.calls.lock().unwrap().clone(),
        vec![(trf_common::ACCOUNT.to_owned(), Some("sub-target".into()))],
        "normal upload must call upload_completed"
    );
    assert_eq!(
        recorder.job_ended_calls.lock().unwrap().len(),
        1,
        "normal upload must not call upload_job_ended"
    );
}

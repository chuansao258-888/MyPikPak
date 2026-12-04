use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc as sync_mpsc,
};

use mypikpak_desktop::platform::mpv::MpvController;
use mypikpak_domain::playback::{EntryId, PlaybackAction};
use tokio::{sync::mpsc, time::timeout};

use super::{
    fake_ffi::FakeMpvApi,
    review3_core::{R3Remote, StaticResolver, build_r3},
    waiting::{WAIT_TIMEOUT, wait_until_async},
};

#[tokio::test]
async fn stalled_native_destroy_does_not_block_switch() {
    let api = Arc::new(FakeMpvApi::default());
    let (events, _receiver) = mpsc::unbounded_channel();
    let controller = Arc::new(MpvController::new(
        api.clone(),
        Arc::new(StaticResolver),
        Arc::new(|_| Some(0x801)),
        false,
        events,
    ));
    let remote = Arc::new(R3Remote {
        refresh_calls: AtomicUsize::new(0),
        fail_refresh_after: Mutex::new(None),
    });
    let (service, _, session, _dir) = timeout(WAIT_TIMEOUT, build_r3(controller, remote))
        .await
        .unwrap();
    let first = timeout(
        WAIT_TIMEOUT,
        service.open(&session, "viewer-1", EntryId("e1".into())),
    )
    .await
    .unwrap()
    .unwrap();
    timeout(WAIT_TIMEOUT, service.wait_for_siblings("viewer-1"))
        .await
        .unwrap();

    // The fake's destroy hook runs before terminate_destroy records completion.
    let entered = Arc::new(AtomicBool::new(false));
    let (unblock, release) = sync_mpsc::channel();
    let release = Mutex::new(Some(release));
    *api.terminate_hook.lock().unwrap() = Some(Box::new({
        let entered = entered.clone();
        move || {
            if let Some(release) = release.lock().unwrap().take() {
                entered.store(true, Ordering::Release);
                let _ = release.recv_timeout(WAIT_TIMEOUT * 2);
            }
        }
    }));
    let switching = tokio::spawn({
        let service = service.clone();
        let session = session.clone();
        let key = first.key.clone();
        async move {
            service
                .control(&key, &session, PlaybackAction::StepNext)
                .await
        }
    });
    wait_until_async("native destroy entered", || entered.load(Ordering::Acquire)).await;
    let current = timeout(WAIT_TIMEOUT, switching)
        .await
        .expect("switch returned with destroy gated")
        .unwrap()
        .unwrap();
    assert_eq!(current.key.generation, first.key.generation + 1);
    assert_eq!(api.handles_count(), 2);
    assert_eq!(api.terminate_calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        service.bootstrap("viewer-1").unwrap().opened.key,
        current.key
    );

    unblock.send(()).unwrap();
    timeout(WAIT_TIMEOUT, service.close_window("viewer-1"))
        .await
        .unwrap();
    assert_eq!(api.snapshot(0, |handle| handle.terminated), 1);
    assert_eq!(api.snapshot(1, |handle| handle.terminated), 1);
}

use std::ffi::CString;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use mypikpak_desktop::platform::mpv::MpvController;
use mypikpak_domain::playback::{EntryId, PlaybackEventKind};
use tokio::sync::{Notify, mpsc};

use super::fake_ffi::{FakeMpvApi, QueuedEvent};
use super::review2::{StaticResolver, build_service};

#[test]
fn mpv_duration_15s_replaces_60s_hint_in_snapshot_and_event() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x202)),
            false,
            tx,
        ));
        let gate = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (svc, sid, _dir) = build_service(ctrl.clone(), gate, entered, release).await;
        let _pump = tokio::spawn(mypikpak_desktop::wiring::run_event_pump(svc.clone(), rx));

        let opened = svc
            .open(&sid, "viewer-1", EntryId("v1".into()))
            .await
            .unwrap();
        assert_eq!(opened.state.duration_ms, 60_000);
        let mut sub = svc.subscribe_events(&opened.key, &sid).await.unwrap();

        api.push_event(
            0,
            QueuedEvent::PropertyDouble {
                name: CString::new("duration").unwrap(),
                val: 15.0,
            },
        );
        api.push_event(0, QueuedEvent::PlaybackRestart);

        let ev = loop {
            let ev = tokio::time::timeout(Duration::from_secs(2), sub.recv())
                .await
                .unwrap()
                .unwrap();
            if ev.kind == PlaybackEventKind::StateChanged
                && ev.state.as_ref().is_some_and(|s| s.duration_ms == 15_000)
            {
                break ev;
            }
        };
        assert_eq!(ev.state.unwrap().duration_ms, 15_000);

        let snap = svc.bootstrap("viewer-1").unwrap();
        assert_eq!(snap.opened.state.duration_ms, 15_000);

        svc.close(&opened.key, &sid).await.unwrap();
    });
}

use std::ffi::CString;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use mypikpak_desktop::platform::mpv::MpvController;
use mypikpak_desktop::wiring::run_event_pump;
use mypikpak_domain::playback::{EntryId, HistoryFilter, PlaybackAction};
use tokio::sync::mpsc;

use super::fake_ffi::{FakeMpvApi, QueuedEvent};
use super::review3_core::{R3Remote, StaticResolver, build_r3};

#[test]
fn ended_during_step_flushes() {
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
            Arc::new(|_| Some(0x803)),
            false,
            tx,
        ));
        let remote = Arc::new(R3Remote {
            refresh_calls: AtomicUsize::new(0),
            fail_refresh_after: Mutex::new(None),
        });
        let (svc, hist, sid, _dir) = build_r3(ctrl, remote).await;
        tokio::spawn(run_event_pump(svc.clone(), rx));

        let seed_op = svc
            .open(&sid, "viewer-1", EntryId("e2".into()))
            .await
            .unwrap();
        api.push_event(
            0,
            QueuedEvent::PropertyDouble {
                name: CString::new("time-pos").unwrap(),
                val: 42.0,
            },
        );
        api.push_event(
            0,
            QueuedEvent::PropertyFlag {
                name: CString::new("pause").unwrap(),
                val: true,
            },
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
        svc.close(&seed_op.key, &sid).await.unwrap();
        let seeded = hist.list(&sid, HistoryFilter::All).unwrap();
        assert_eq!(
            seeded
                .iter()
                .find(|r| r.entry_id.0 == "e2")
                .unwrap()
                .position_ms,
            42_000
        );

        let op = svc
            .open(&sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        api.auto_loaded_on_loadfile.store(false, Ordering::SeqCst);
        let api2 = api.clone();
        let h = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            api2.push_event(
                2,
                QueuedEvent::PropertyDouble {
                    name: CString::new("duration").unwrap(),
                    val: 60.0,
                },
            );
            api2.push_event(
                2,
                QueuedEvent::PropertyDouble {
                    name: CString::new("time-pos").unwrap(),
                    val: 60.0,
                },
            );
            api2.push_event(
                2,
                QueuedEvent::PropertyFlag {
                    name: CString::new("eof-reached").unwrap(),
                    val: true,
                },
            );
            api2.push_event(
                2,
                QueuedEvent::PropertyFlag {
                    name: CString::new("pause").unwrap(),
                    val: true,
                },
            );
            api2.push_event(2, QueuedEvent::FileLoaded);
        });
        let step_res = svc
            .control(&op.key, &sid, PlaybackAction::StepNext)
            .await
            .unwrap();
        h.await.unwrap();
        tokio::time::sleep(Duration::from_millis(40)).await;
        let ended_rows = hist.list(&sid, HistoryFilter::All).unwrap();
        let e2_row = ended_rows.iter().find(|r| r.entry_id.0 == "e2").unwrap();
        assert_eq!(e2_row.position_ms, 0);
        svc.close(&step_res.key, &sid).await.unwrap();
    });
}

#[test]
fn paused_during_step_stores_the_position() {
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
            Arc::new(|_| Some(0x805)),
            false,
            tx,
        ));
        let remote = Arc::new(R3Remote {
            refresh_calls: AtomicUsize::new(0),
            fail_refresh_after: Mutex::new(None),
        });
        let (svc, hist, sid, _dir) = build_r3(ctrl, remote).await;
        tokio::spawn(run_event_pump(svc.clone(), rx));

        let op = svc
            .open(&sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        api.auto_loaded_on_loadfile.store(false, Ordering::SeqCst);
        let api2 = api.clone();
        let h = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            api2.push_event(
                1,
                QueuedEvent::PropertyDouble {
                    name: CString::new("duration").unwrap(),
                    val: 60.0,
                },
            );
            api2.push_event(
                1,
                QueuedEvent::PropertyDouble {
                    name: CString::new("time-pos").unwrap(),
                    val: 33.0,
                },
            );
            api2.push_event(
                1,
                QueuedEvent::PropertyFlag {
                    name: CString::new("pause").unwrap(),
                    val: true,
                },
            );
            api2.push_event(1, QueuedEvent::FileLoaded);
        });
        let step_res = svc
            .control(&op.key, &sid, PlaybackAction::StepNext)
            .await
            .unwrap();
        h.await.unwrap();
        tokio::time::sleep(Duration::from_millis(40)).await;
        let rows = hist.list(&sid, HistoryFilter::All).unwrap();
        let e2_row = rows.iter().find(|r| r.entry_id.0 == "e2").unwrap();
        assert_eq!(e2_row.position_ms, 33_000);
        svc.close(&step_res.key, &sid).await.unwrap();
    });
}

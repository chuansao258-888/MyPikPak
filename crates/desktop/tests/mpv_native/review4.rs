use std::ffi::CString;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use mypikpak_desktop::platform::mpv::MpvController;
use mypikpak_desktop::wiring::run_event_pump;
use mypikpak_domain::playback::{
    EntryId, HistoryFilter, PlaybackAction, PlaybackEventKind, PlaybackPhase,
};
use tokio::sync::mpsc;

use super::fake_ffi::{FakeMpvApi, QueuedEvent};
use super::review3_core::{R3Remote, StaticResolver, build_r3};
use super::waiting::wait_until_async;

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
        let mut seed_sub = svc.subscribe_events(&seed_op.key, &sid).await.unwrap();
        api.push_event(
            0,
            QueuedEvent::PropertyDouble {
                name: CString::new("time-pos").unwrap(),
                val: 42.0,
            },
        );
        api.push_event(0, QueuedEvent::PlaybackRestart);
        api.push_event(
            0,
            QueuedEvent::PropertyFlag {
                name: CString::new("pause").unwrap(),
                val: true,
            },
        );
        // Waiting until the pump has actually applied the tick and the pause
        // (both visible to the subscriber) instead of sleeping a fixed time:
        // the close below must flush the applied 42 s position.
        let (mut saw_pos, mut saw_paused) = (false, false);
        wait_until_async("seed position and pause applied", || {
            while let Ok(ev) = seed_sub.try_recv() {
                if ev.kind == PlaybackEventKind::PositionTick && ev.position_ms == Some(42_000) {
                    saw_pos = true;
                }
                if ev.kind == PlaybackEventKind::StateChanged
                    && ev
                        .state
                        .as_ref()
                        .is_some_and(|s| s.phase == PlaybackPhase::Paused)
                {
                    saw_paused = true;
                }
            }
            saw_pos && saw_paused
        })
        .await;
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
        svc.wait_for_siblings("viewer-1").await;
        api.auto_loaded_on_loadfile.store(false, Ordering::SeqCst);
        let api2 = api.clone();
        let h = tokio::spawn(async move {
            // Step-next reconnects into the third handle; `loadfile` proves
            // its loaded waiter was registered (registration precedes the
            // command), so the queued events below cannot be missed.
            wait_until_async("step handle created", || api2.handles_count() >= 3).await;
            wait_until_async("step loadfile submitted", || {
                api2.command_seen(2, "loadfile")
            })
            .await;
            api2.push_event(
                2,
                QueuedEvent::PropertyDouble {
                    name: CString::new("duration").unwrap(),
                    val: 60.0,
                },
            );
            api2.push_event(2, QueuedEvent::PlaybackRestart);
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
        wait_until_async("ended flush resets e2 history", || {
            hist.list(&sid, HistoryFilter::All)
                .unwrap()
                .iter()
                .find(|r| r.entry_id.0 == "e2")
                .is_some_and(|r| r.position_ms == 0)
        })
        .await;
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
        svc.wait_for_siblings("viewer-1").await;
        api.auto_loaded_on_loadfile.store(false, Ordering::SeqCst);
        let api2 = api.clone();
        let h = tokio::spawn(async move {
            // Same ordering argument as in the first test of this file.
            wait_until_async("step handle created", || api2.handles_count() >= 2).await;
            wait_until_async("step loadfile submitted", || {
                api2.command_seen(1, "loadfile")
            })
            .await;
            api2.push_event(
                1,
                QueuedEvent::PropertyDouble {
                    name: CString::new("duration").unwrap(),
                    val: 60.0,
                },
            );
            api2.push_event(1, QueuedEvent::PlaybackRestart);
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
        wait_until_async("paused step stores the position", || {
            hist.list(&sid, HistoryFilter::All)
                .unwrap()
                .iter()
                .find(|r| r.entry_id.0 == "e2")
                .is_some_and(|r| r.position_ms == 33_000)
        })
        .await;
        let rows = hist.list(&sid, HistoryFilter::All).unwrap();
        let e2_row = rows.iter().find(|r| r.entry_id.0 == "e2").unwrap();
        assert_eq!(e2_row.position_ms, 33_000);
        svc.close(&step_res.key, &sid).await.unwrap();
    });
}

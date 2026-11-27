use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use mypikpak_core::playback::{MediaSessionController, MediaStart, PinFuture, PlaybackService};
use mypikpak_desktop::platform::mpv::MpvController;
use mypikpak_desktop::platform::mpv::swap::PauseClock;
use mypikpak_desktop::wiring::run_event_pump;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{
    EntryId, PlaybackAction, PlaybackEvent, PlaybackEventKind, PlaybackId, PlaybackRate,
    SessionKey, StreamGrant, WindowLabel,
};
use tokio::sync::mpsc;

use super::fake_ffi::FakeMpvApi;
use super::review3_core::{R3Remote, StaticResolver, build_r3};
use super::waiting::wait_until_async;

#[test]
fn buffered_events_are_applied_before_newer_ones() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let started = Arc::new(AtomicBool::new(false));
        struct GateCtrl(Arc<AtomicBool>, mpsc::UnboundedSender<PlaybackEvent>);
        impl MediaSessionController for GateCtrl {
            fn start<'a>(
                &'a self,
                k: &'a SessionKey,
                _: MediaStart,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                let k = k.clone();
                Box::pin(async move {
                    if k.generation == 2 {
                        self.0.store(true, Ordering::SeqCst);
                        let _ = self.1.send(PlaybackEvent {
                            session: k,
                            kind: PlaybackEventKind::Buffering,
                            state: None,
                            position_ms: Some(111),
                            tracks: None,
                            film: None,
                        });
                    }
                    Ok(())
                })
            }
            fn play<'a>(&'a self, _: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn pause<'a>(&'a self, _: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn seek<'a>(
                &'a self,
                _: &'a SessionKey,
                _: u64,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn set_rate<'a>(
                &'a self,
                _: &'a SessionKey,
                _: mypikpak_domain::playback::PlaybackRate,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn set_volume<'a>(
                &'a self,
                _: &'a SessionKey,
                _: u8,
                _: bool,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn select_track<'a>(
                &'a self,
                _: &'a SessionKey,
                _: mypikpak_domain::playback::TrackKind,
                _: Option<&'a str>,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn load_subtitle<'a>(
                &'a self,
                _: &'a SessionKey,
                _: mypikpak_core::playback::SubtitleSource,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn switch_variant<'a>(
                &'a self,
                _: &'a SessionKey,
                _: MediaStart,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn release_once<'a>(
                &'a self,
                _: &'a SessionKey,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
        }
        let (tx, rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(GateCtrl(started, tx.clone()));
        let remote = Arc::new(R3Remote {
            refresh_calls: AtomicUsize::new(0),
            fail_refresh_after: Mutex::new(None),
        });
        let (svc, _, sid, _dir) = build_r3(ctrl, remote).await;
        tokio::spawn(run_event_pump(svc.clone(), rx));
        let op = svc
            .open(&sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        svc.wait_for_siblings("viewer-1").await;
        let mut sub = svc.subscribe_events(&op.key, &sid).await.unwrap();
        let step_res = svc
            .control(&op.key, &sid, PlaybackAction::StepNext)
            .await
            .unwrap();
        tx.send(PlaybackEvent {
            session: step_res.key.clone(),
            kind: PlaybackEventKind::Buffering,
            state: None,
            position_ms: Some(222),
            tracks: None,
            film: None,
        })
        .unwrap();
        let e1 = tokio::time::timeout(Duration::from_secs(2), sub.recv())
            .await
            .unwrap()
            .unwrap();
        let e2 = tokio::time::timeout(Duration::from_secs(2), sub.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!((e1.position_ms, e2.position_ms), (Some(111), Some(222)));
    });
}

#[test]
fn buffer_is_bounded() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        // Deterministic in-flight guarantee instead of a fixed delay: after
        // the burst, `start` sends a sentinel tick carrying an impossible
        // generation through the same channel. The pump consumes FIFO and
        // applies each event synchronously inside one task poll, so the
        // sentinel surfacing as `stale_event_count >= 1` proves all 200 ticks
        // were buffered while `start` is still in flight; the step commit then
        // drains exactly one collapsed tick.
        struct BurstCtrl(
            mpsc::UnboundedSender<PlaybackEvent>,
            Arc<std::sync::OnceLock<Arc<PlaybackService>>>,
        );
        impl MediaSessionController for BurstCtrl {
            fn start<'a>(
                &'a self,
                k: &'a SessionKey,
                _: MediaStart,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                let k = k.clone();
                Box::pin(async move {
                    if k.generation == 2 {
                        for i in 1..=200_u64 {
                            let _ = self.0.send(PlaybackEvent {
                                session: k.clone(),
                                kind: PlaybackEventKind::PositionTick,
                                state: None,
                                position_ms: Some(i),
                                tracks: None,
                                film: None,
                            });
                        }
                        let _ = self.0.send(PlaybackEvent {
                            session: SessionKey {
                                generation: u64::MAX,
                                ..k.clone()
                            },
                            kind: PlaybackEventKind::PositionTick,
                            state: None,
                            position_ms: Some(0),
                            tracks: None,
                            film: None,
                        });
                        let svc = self.1.clone();
                        wait_until_async("pump buffered all 200 burst ticks", move || {
                            svc.get().is_some_and(|s| s.stale_event_count() >= 1)
                        })
                        .await;
                    }
                    Ok(())
                })
            }
            fn play<'a>(&'a self, _: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn pause<'a>(&'a self, _: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn seek<'a>(
                &'a self,
                _: &'a SessionKey,
                _: u64,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn set_rate<'a>(
                &'a self,
                _: &'a SessionKey,
                _: mypikpak_domain::playback::PlaybackRate,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn set_volume<'a>(
                &'a self,
                _: &'a SessionKey,
                _: u8,
                _: bool,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn select_track<'a>(
                &'a self,
                _: &'a SessionKey,
                _: mypikpak_domain::playback::TrackKind,
                _: Option<&'a str>,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn load_subtitle<'a>(
                &'a self,
                _: &'a SessionKey,
                _: mypikpak_core::playback::SubtitleSource,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn switch_variant<'a>(
                &'a self,
                _: &'a SessionKey,
                _: MediaStart,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
            fn release_once<'a>(
                &'a self,
                _: &'a SessionKey,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                Box::pin(async { Ok(()) })
            }
        }
        let (tx, rx) = mpsc::unbounded_channel();
        let svc_slot: Arc<std::sync::OnceLock<Arc<PlaybackService>>> =
            Arc::new(std::sync::OnceLock::new());
        let ctrl = Arc::new(BurstCtrl(tx, svc_slot.clone()));
        let remote = Arc::new(R3Remote {
            refresh_calls: AtomicUsize::new(0),
            fail_refresh_after: Mutex::new(None),
        });
        let (svc, _, sid, _dir) = build_r3(ctrl, remote).await;
        let _ = svc_slot.set(svc.clone());
        tokio::spawn(run_event_pump(svc.clone(), rx));
        let op = svc
            .open(&sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        svc.wait_for_siblings("viewer-1").await;
        let mut sub = svc.subscribe_events(&op.key, &sid).await.unwrap();
        svc.control(&op.key, &sid, PlaybackAction::StepNext)
            .await
            .unwrap();
        let mut ticks = 0;
        let mut last_pos = None;
        wait_until_async("collapsed tick reaches the subscriber", || {
            while let Ok(ev) = sub.try_recv() {
                if ev.kind == PlaybackEventKind::PositionTick {
                    ticks += 1;
                    last_pos = ev.position_ms;
                }
            }
            ticks >= 1
        })
        .await;
        // Settle sleep proving a negative: once one tick is seen, give a
        // hypothetical un-collapsed second tick time to arrive.
        tokio::time::sleep(Duration::from_millis(30)).await;
        while let Ok(ev) = sub.try_recv() {
            if ev.kind == PlaybackEventKind::PositionTick {
                ticks += 1;
                last_pos = ev.position_ms;
            }
        }
        assert_eq!(ticks, 1, "expected collapsed tick, got {ticks}");
        assert_eq!(last_pos, Some(200));
    });
}

#[test]
fn pending_key_is_cleared_on_every_error_path() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x804)),
            false,
            tx,
        ));
        let remote = Arc::new(R3Remote {
            refresh_calls: AtomicUsize::new(0),
            fail_refresh_after: Mutex::new(None),
        });
        let (svc, _, sid, _dir) = build_r3(ctrl, remote).await;
        let op = svc
            .open(&sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        svc.wait_for_siblings("viewer-1").await;
        api.fail_initialize_on_call.store(2, Ordering::SeqCst);
        assert!(
            svc.control(&op.key, &sid, PlaybackAction::StepNext)
                .await
                .is_err()
        );
        svc.apply_media_event_sync(PlaybackEvent {
            session: SessionKey {
                generation: 2,
                ..op.key.clone()
            },
            kind: PlaybackEventKind::Buffering,
            state: None,
            position_ms: None,
            tracks: None,
            film: None,
        });
        assert_eq!(svc.stale_event_count(), 1);
        svc.close(&op.key, &sid).await.unwrap();
    });
}

#[test]
fn timer_is_cancelled_on_release() {
    struct NeverClock;
    impl PauseClock for NeverClock {
        fn sleep(&self, _: Duration) -> PinFuture<'_, ()> {
            Box::pin(std::future::pending())
        }
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::with_clock(
            api,
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x908)),
            false,
            Arc::new(NeverClock),
            tx,
        );
        let key = SessionKey {
            playback_id: PlaybackId("pb-cancel".into()),
            window_label: WindowLabel("viewer-1".into()),
            generation: 1,
        };
        let st = MediaStart {
            account: "acc-1".into(),
            grant: StreamGrant::new("g1".into()),
            variant_id: "original".into(),
            position_ms: 0,
            rate: PlaybackRate::R1_0,
            volume: 80,
            muted: false,
            paused: true,
            audio_track: None,
            subtitle: None,
        };
        ctrl.start(&key, st).await.unwrap();
        assert_eq!(ctrl.active_timer_count(), 1);
        ctrl.release_once(&key).await.unwrap();
        // The cancellation lands when the runtime next polls the aborted
        // timer task, so wait (bounded) for the counter to drop to zero.
        wait_until_async("timer task removed on release", || {
            ctrl.active_timer_count() == 0
        })
        .await;
        // Settle sleep proving a negative: no replacement timer may appear.
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(ctrl.active_timer_count(), 0);
    });
}

#[test]
fn failed_attach_closes_the_session_and_the_next_open_works() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        api.fail_initialize_on_call.store(1, Ordering::SeqCst);
        let (tx, _rx) = mpsc::unbounded_channel();
        let wid: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
        let wid2 = wid.clone();
        let ctrl = MpvController::new(
            api,
            Arc::new(StaticResolver),
            Arc::new(move |_| *wid2.lock().unwrap()),
            false,
            tx,
        );
        let mk = |id: &str| SessionKey {
            playback_id: PlaybackId(id.into()),
            window_label: WindowLabel("viewer-1".into()),
            generation: 1,
        };
        let st = |g: &str| MediaStart {
            account: "acc-1".into(),
            grant: StreamGrant::new(g.into()),
            variant_id: "original".into(),
            position_ms: 0,
            rate: PlaybackRate::R1_0,
            volume: 80,
            muted: false,
            paused: false,
            audio_track: None,
            subtitle: None,
        };
        ctrl.start(&mk("pb-a1"), st("g1")).await.unwrap();
        *wid.lock().unwrap() = Some(0x909);
        assert!(ctrl.attach_window("viewer-1", 0x909).await.is_err());
        assert_eq!(ctrl.session_count(), 0);
        ctrl.start(&mk("pb-a2"), st("g2")).await.unwrap();
        assert_eq!(ctrl.session_count(), 1);
        ctrl.release_once(&mk("pb-a2")).await.unwrap();
    });
}

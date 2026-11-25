use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mypikpak_core::capability::{AdapterKind, CapabilityService};
use mypikpak_core::playback::{
    DefaultAppOpener, FilmSource, HistoryService, HostActionSink, MediaDescriptor,
    MediaSessionController, MediaStart, PinFuture, PlaybackClock, PlaybackRemote, PlaybackService,
    SiblingsPage,
};
use mypikpak_core::session::SessionService;
use mypikpak_desktop::platform::credentials::FakeCredentialStore;
use mypikpak_desktop::platform::mpv::{GrantResolver, MpvController, SecretText};
use mypikpak_desktop::wiring::run_event_pump;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{
    EntryId, MediaCategory, MediaEntryRef, MediaVariant, PlaybackEvent, PlaybackEventKind,
    PlaybackFailure, PlaybackId, PlaybackPhase, PlaybackRate, SessionKey, StreamGrant,
    VariantLabel, WindowLabel,
};
use mypikpak_provider_fake::auth::{Account, FakeAuth};
use tokio::sync::{Notify, mpsc};

use super::fake_ffi::{FakeMpvApi, FakeTrackSpec, QueuedEvent};

struct StaticResolver;
impl GrantResolver for StaticResolver {
    fn resolve(&self, _account: &str, grant: &StreamGrant) -> Result<SecretText, DomainError> {
        Ok(SecretText::new(format!(
            "https://cdn.example.invalid/{}.mp4",
            grant.expose()
        )))
    }
}

fn make_key(generation: u64) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId("pb-real-123".into()),
        window_label: WindowLabel("viewer-1".into()),
        generation,
    }
}

fn make_start(grant: &str) -> MediaStart {
    MediaStart {
        account: "acc-1".into(),
        grant: StreamGrant::new(grant.into()),
        variant_id: "original".into(),
        position_ms: 0,
        rate: PlaybackRate::R1_0,
        volume: 80,
        muted: false,
        paused: false,
        audio_track: None,
        subtitle: None,
    }
}

struct ZeroClock;
impl PlaybackClock for ZeroClock {
    fn now_ms(&self) -> i64 {
        1_000_000
    }
}

struct ReviewRemote {
    gate_refresh: Arc<AtomicBool>,
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

impl PlaybackRemote for ReviewRemote {
    fn resolve<'a>(
        &'a self,
        _: &'a str,
        _: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        Box::pin(async move {
            Ok(MediaDescriptor {
                duration_ms: 60_000,
                variants: vec![MediaVariant {
                    variant_id: "orig".into(),
                    label: VariantLabel::Original,
                    selectable: true,
                }],
            })
        })
    }
    fn refresh<'a>(
        &'a self,
        _: &'a str,
        _: &'a EntryId,
        _: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
        Box::pin(async move {
            if self.gate_refresh.load(Ordering::SeqCst) {
                self.entered.notify_waiters();
                self.release.notified().await;
            }
            Ok(StreamGrant::new("g-refreshed".into()))
        })
    }
}

struct DummyFilms;
impl FilmSource for DummyFilms {
    fn entry<'a>(
        &'a self,
        _: &'a str,
        id: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaEntryRef, DomainError>> {
        let id = id.clone();
        Box::pin(async move {
            Ok(MediaEntryRef {
                entry_id: id,
                entry_name: "v.mp4".into(),
                category: MediaCategory::Video,
                parent_id: None,
            })
        })
    }
    fn siblings<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a EntryId>,
        _: MediaCategory,
        _: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
        Box::pin(async {
            Ok(SiblingsPage {
                items: vec![],
                next_cursor: None,
            })
        })
    }
}

struct DummyHost;
impl HostActionSink for DummyHost {
    fn request<'a>(
        &'a self,
        _: &'a mypikpak_domain::playback::ViewerHostAction,
        _: &'a MediaEntryRef,
        _: &'a SessionKey,
    ) -> PinFuture<'a, Result<bool, DomainError>> {
        Box::pin(async { Ok(true) })
    }
}

struct DummyOpener;
impl DefaultAppOpener for DummyOpener {
    fn open<'a>(&'a self, _: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

async fn build_service(
    controller: Arc<dyn MediaSessionController>,
    gate_refresh: Arc<AtomicBool>,
    entered: Arc<Notify>,
    release: Arc<Notify>,
) -> (Arc<PlaybackService>, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(
        mypikpak_storage_sqlite::SqliteTransferStore::open(&dir.path().join("r2.sqlite3")).unwrap(),
    );
    let catalog = include_str!("../../../../specs/providers/pikpak/catalog.json");
    let cap = Arc::new(
        CapabilityService::new(
            catalog,
            &[
                ("auth.session.login", AdapterKind::Fake),
                ("media.stream.resolve", AdapterKind::Fake),
            ],
        )
        .unwrap(),
    );
    let sess = Arc::new(SessionService::new(
        "r2".into(),
        cap.clone(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
    ));
    let sid = sess
        .restore_or_get_session()
        .await
        .unwrap()
        .session
        .unwrap()
        .session_id;
    let hist = Arc::new(HistoryService::new(
        db,
        Arc::new(ZeroClock),
        Arc::new(|| Some("tok".into())),
        sess.clone(),
    ));
    let svc = Arc::new(PlaybackService::new(
        cap,
        sess,
        Arc::new(ReviewRemote {
            gate_refresh,
            entered,
            release,
        }),
        Arc::new(DummyFilms),
        controller,
        hist,
        Arc::new(DummyOpener),
        Arc::new(DummyHost),
    ));
    (svc, sid, dir)
}

#[test]
fn tracks_and_duration_are_reported_after_a_swap() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x201)),
            false,
            tx,
        );
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();
        while rx.try_recv().is_ok() {}
        api.auto_loaded_on_loadfile.store(false, Ordering::SeqCst);

        let api2 = api.clone();
        let sw = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            api2.push_event(
                1,
                QueuedEvent::PropertyDouble {
                    name: CString::new("duration").unwrap(),
                    val: 120.0,
                },
            );
            api2.push_event(
                1,
                QueuedEvent::Tracks {
                    items: vec![FakeTrackSpec {
                        id: "1".into(),
                        kind: "audio".into(),
                        title: "English".into(),
                        lang: Some("eng".into()),
                        selected: true,
                        external: false,
                    }],
                },
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
            api2.push_event(1, QueuedEvent::FileLoaded);
        });
        ctrl.switch_variant(&key, make_start("g2")).await.unwrap();
        sw.await.unwrap();

        let (mut saw_dur, mut saw_tracks) = (false, false);
        while let Ok(ev) = rx.try_recv() {
            if let Some(st) = ev.state {
                if st.duration_ms == 120_000 {
                    saw_dur = true;
                }
                if !st.tracks.is_empty() && st.tracks[0].label == "English" {
                    saw_tracks = true;
                }
            }
        }
        assert!(saw_dur && saw_tracks);
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn snapshot_is_sent_once_when_enabled() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x202)),
            false,
            tx,
        );
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();
        while rx.try_recv().is_ok() {}
        api.auto_loaded_on_loadfile.store(false, Ordering::SeqCst);
        let api2 = api.clone();
        let sw = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            api2.push_event(1, QueuedEvent::FileLoaded);
        });
        ctrl.switch_variant(&key, make_start("g2")).await.unwrap();
        sw.await.unwrap();

        let (mut state_cnt, mut tracks_cnt) = (0, 0);
        while let Ok(ev) = rx.try_recv() {
            match ev.kind {
                PlaybackEventKind::StateChanged => state_cnt += 1,
                PlaybackEventKind::TracksChanged => tracks_cnt += 1,
                _ => {}
            }
        }
        assert_eq!((state_cnt, tracks_cnt), (1, 1));
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn attached_player_events_carry_the_original_key() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, rx) = mpsc::unbounded_channel();
        let wid: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
        let wid2 = wid.clone();
        let ctrl = Arc::new(MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(move |_| *wid2.lock().unwrap()),
            false,
            tx,
        ));
        let (svc, sid, _dir) = build_service(
            ctrl.clone(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Notify::new()),
            Arc::new(Notify::new()),
        )
        .await;
        tokio::spawn(run_event_pump(svc.clone(), rx));

        let op = svc
            .open(&sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        let mut sub = svc.subscribe_events(&op.key, &sid).await.unwrap();
        *wid.lock().unwrap() = Some(0x303);
        ctrl.attach_window("viewer-1", 0x303).await.unwrap();

        api.push_event(
            0,
            QueuedEvent::PropertyDouble {
                name: CString::new("time-pos").unwrap(),
                val: 2.5,
            },
        );
        let ev = tokio::time::timeout(Duration::from_secs(2), sub.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ev.session, op.key);
        assert_eq!(ev.kind, PlaybackEventKind::PositionTick);
        assert_eq!(ev.position_ms, Some(2500));
        assert_eq!(svc.stale_event_count(), 0);
        ctrl.release_once(&op.key).await.unwrap();
    });
}

#[test]
fn order_is_kept_around_failed() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(MpvController::new(
            api,
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x404)),
            false,
            tx,
        ));
        let gate = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (svc, sid, _dir) =
            build_service(ctrl.clone(), gate.clone(), entered.clone(), release.clone()).await;
        let op = svc
            .open(&sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        gate.store(true, Ordering::SeqCst);
        let mut sub = svc.subscribe_events(&op.key, &sid).await.unwrap();

        let (pump_tx, pump_rx) = mpsc::unbounded_channel();
        tokio::spawn(run_event_pump(svc.clone(), pump_rx));

        pump_tx
            .send(PlaybackEvent {
                session: op.key.clone(),
                kind: PlaybackEventKind::Failed,
                state: Some(mypikpak_domain::playback::PlaybackState {
                    phase: PlaybackPhase::Failed(PlaybackFailure::LinkExpired),
                    ..Default::default()
                }),
                position_ms: Some(100),
                tracks: None,
            })
            .unwrap();
        pump_tx
            .send(PlaybackEvent {
                session: op.key.clone(),
                kind: PlaybackEventKind::Buffering,
                state: None,
                position_ms: Some(200),
                tracks: None,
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
        assert_eq!(e1.kind, PlaybackEventKind::Failed);
        assert_eq!(e2.kind, PlaybackEventKind::Buffering);
        gate.store(false, Ordering::SeqCst);
        release.notify_one();
        ctrl.release_once(&op.key).await.unwrap();
    });
}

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

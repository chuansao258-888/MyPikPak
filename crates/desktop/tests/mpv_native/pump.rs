use std::ffi::CString;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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
    PlaybackId, PlaybackRate, SessionKey, StreamGrant, TrackKind, VariantLabel, WindowLabel,
};
use mypikpak_provider_fake::auth::{Account, FakeAuth};
use tokio::sync::{Notify, mpsc};

use super::fake_ffi::{FakeMpvApi, QueuedEvent};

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
        playback_id: PlaybackId("pb-pump".into()),
        window_label: WindowLabel("viewer-1".into()),
        generation,
    }
}

fn make_start(grant: &str, paused: bool, muted: bool) -> MediaStart {
    MediaStart {
        account: "acc-1".into(),
        grant: StreamGrant::new(grant.into()),
        variant_id: "original".into(),
        position_ms: 0,
        rate: PlaybackRate::R1_0,
        volume: 80,
        muted,
        paused,
        audio_track: None,
        subtitle: None,
    }
}

#[test]
fn closing_the_old_player_emits_nothing() {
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
            Arc::new(|_| Some(0x10b)),
            false,
            tx,
        );

        let k1 = make_key(1);
        ctrl.start(&k1, make_start("g1", false, false))
            .await
            .unwrap();
        // The fake (like libmpv) only surfaces SHUTDOWN after terminate, so
        // the event thread cannot emit Closed while the session is live;
        // the drain below asserts that the release path itself stays silent.
        api.push_event(0, QueuedEvent::Shutdown);
        ctrl.release_once(&k1).await.unwrap();
        while let Ok(ev) = rx.try_recv() {
            assert_ne!(ev.kind, PlaybackEventKind::Closed);
        }
    });
}

struct GatedReconnectRemote {
    gate_refresh: Arc<AtomicBool>,
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

impl PlaybackRemote for GatedReconnectRemote {
    fn sound_link<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a mypikpak_domain::playback::EntryId,
    ) -> mypikpak_core::playback::PinFuture<
        'a,
        Result<mypikpak_core::playback::SoundLink, mypikpak_domain::error::DomainError>,
    > {
        Box::pin(async { Err(mypikpak_domain::error::DomainError::UnsupportedCapability) })
    }

    fn resolve<'a>(
        &'a self,
        _: &'a str,
        _: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        Box::pin(async {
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
                self.entered.notify_one();
                self.release.notified().await;
            }
            Ok(StreamGrant::new("g-new".into()))
        })
    }
}

struct StubFilm;
impl FilmSource for StubFilm {
    fn entry<'a>(
        &'a self,
        _: &'a str,
        id: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaEntryRef, DomainError>> {
        let id = id.clone();
        Box::pin(async move {
            Ok(MediaEntryRef {
                width: None,
                height: None,
                entry_id: id,
                entry_name: "v.mp4".into(),
                category: MediaCategory::Video,
                parent_id: None,
                size_bytes: None,
                modified_at: None,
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

struct StubCtrl;
impl MediaSessionController for StubCtrl {
    fn start<'a>(
        &'a self,
        _: &'a SessionKey,
        _: MediaStart,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
    fn play<'a>(&'a self, _: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
    fn pause<'a>(&'a self, _: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
    fn seek<'a>(&'a self, _: &'a SessionKey, _: u64) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
    fn set_rate<'a>(
        &'a self,
        _: &'a SessionKey,
        _: PlaybackRate,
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
        _: TrackKind,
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
    fn release_once<'a>(&'a self, _: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

struct StubClock;
impl PlaybackClock for StubClock {
    fn now_ms(&self) -> i64 {
        1_000
    }
}
struct StubOpener;
impl DefaultAppOpener for StubOpener {
    fn open<'a>(&'a self, _: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}
struct StubSink;
impl HostActionSink for StubSink {
    fn request<'a>(
        &'a self,
        _: &'a mypikpak_domain::playback::ViewerHostAction,
        _: &'a MediaEntryRef,
        _: &'a SessionKey,
    ) -> PinFuture<'a, Result<bool, DomainError>> {
        Box::pin(async { Ok(false) })
    }
}

async fn build_pump_service(
    gate_refresh: Arc<AtomicBool>,
    entered: Arc<Notify>,
    release: Arc<Notify>,
) -> (Arc<PlaybackService>, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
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
        "pump".into(),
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
        Arc::new(StubClock),
        Arc::new(|| Some("tok".into())),
        sess.clone(),
    ));
    let svc = Arc::new(PlaybackService::new(
        cap,
        sess,
        Arc::new(GatedReconnectRemote {
            gate_refresh,
            entered,
            release,
        }),
        Arc::new(StubFilm),
        Arc::new(StubCtrl),
        hist,
        Arc::new(StubOpener),
        Arc::new(StubSink),
    ));
    (svc, sid, dir)
}

#[test]
fn pump_is_not_blocked_by_reconnect() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let gate_refresh = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (svc, sid, _dir) =
            build_pump_service(gate_refresh.clone(), entered.clone(), release.clone()).await;
        let op_a = svc
            .open(&sid, "viewer-1", EntryId("a".into()))
            .await
            .unwrap();
        let op_b = svc
            .open(&sid, "viewer-2", EntryId("b".into()))
            .await
            .unwrap();
        let mut sub_b = svc.subscribe_events(&op_b.key, &sid).await.unwrap();

        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(run_event_pump(svc.clone(), rx));

        gate_refresh.store(true, Ordering::SeqCst);
        tx.send(PlaybackEvent {
            session: op_a.key.clone(),
            kind: PlaybackEventKind::Failed,
            state: None,
            position_ms: None,
            tracks: None,
            film: None,
        })
        .unwrap();
        entered.notified().await;

        tx.send(PlaybackEvent {
            session: op_b.key.clone(),
            kind: PlaybackEventKind::PositionTick,
            state: None,
            position_ms: Some(4_200),
            tracks: None,
            film: None,
        })
        .unwrap();
        let ev = tokio::time::timeout(Duration::from_secs(2), sub_b.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ev.position_ms, Some(4_200));
        release.notify_one();
    });
}

#[test]
fn per_session_order_is_kept() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let gate_refresh = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (svc, sid, _dir) = build_pump_service(gate_refresh, entered, release).await;
        let op = svc
            .open(&sid, "viewer-1", EntryId("a".into()))
            .await
            .unwrap();
        let mut sub = svc.subscribe_events(&op.key, &sid).await.unwrap();

        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(run_event_pump(svc.clone(), rx));

        for (kind, pos) in [
            (PlaybackEventKind::Buffering, 100_u64),
            (PlaybackEventKind::PositionTick, 200_u64),
            (PlaybackEventKind::Buffering, 300_u64),
        ] {
            tx.send(PlaybackEvent {
                session: op.key.clone(),
                kind,
                state: None,
                position_ms: Some(pos),
                tracks: None,
                film: None,
            })
            .unwrap();
            let ev = tokio::time::timeout(Duration::from_secs(2), sub.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(ev.position_ms, Some(pos));
        }
    });
}

#[test]
fn ticks_are_limited_per_session() {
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
            Arc::new(|_| Some(0x10c)),
            false,
            tx,
        );
        let k1 = make_key(1);
        ctrl.start(&k1, make_start("g1", false, false))
            .await
            .unwrap();
        while rx.try_recv().is_ok() {}

        for i in 1..=10 {
            api.push_event(
                0,
                QueuedEvent::PropertyDouble {
                    name: CString::new("time-pos").unwrap(),
                    val: i as f64,
                },
            );
        }
        // The first time-pos always forwards; wait for it so the rate-limit
        // window below is measured from real progress, not from a fixed sleep.
        let first = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("first tick not forwarded within 5s")
            .expect("event channel closed");
        assert_eq!(first.kind, PlaybackEventKind::PositionTick);
        let window_start = std::time::Instant::now();
        let mut count = 1_usize;
        // Window: within ~80 ms of the first tick no extra tick may pass.
        while window_start.elapsed() < Duration::from_millis(80) {
            while let Ok(ev) = rx.try_recv() {
                if ev.kind == PlaybackEventKind::PositionTick {
                    count += 1;
                }
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        assert!(count <= 2, "expected <= 2 ticks in <100ms, got {count}");
        ctrl.release_once(&k1).await.unwrap();
    });
}

use std::ffi::CString;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::Duration;

use mypikpak_core::capability::{AdapterKind, CapabilityService};
use mypikpak_core::playback::{
    DefaultAppOpener, FilmSource, HistoryService, HostActionSink, MediaDescriptor,
    MediaSessionController, MediaStart, PinFuture, PlaybackClock, PlaybackRemote, PlaybackService,
    SiblingsPage,
};
use mypikpak_core::session::SessionService;
use mypikpak_desktop::platform::credentials::FakeCredentialStore;
use mypikpak_desktop::platform::mpv::swap::PauseClock;
use mypikpak_desktop::platform::mpv::{GrantResolver, MpvController, SecretText};
use mypikpak_desktop::wiring::run_event_pump;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{
    EntryId, MediaCategory, MediaEntryRef, MediaVariant, PlaybackId, PlaybackRate, SessionKey,
    StreamGrant, VariantLabel, WindowLabel,
};
use mypikpak_provider_fake::auth::{Account, FakeAuth};
use tokio::sync::{Notify, mpsc};

use super::fake_ffi::{FakeMpvApi, QueuedEvent};
use super::waiting::wait_until_async;

struct StaticResolver;
impl GrantResolver for StaticResolver {
    fn resolve(&self, _account: &str, grant: &StreamGrant) -> Result<SecretText, DomainError> {
        Ok(SecretText::new(format!(
            "https://cdn.example.invalid/{}.mp4",
            grant.expose()
        )))
    }
}

fn make_key(id: &str, generation: u64) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId(id.into()),
        window_label: WindowLabel("viewer-1".into()),
        generation,
    }
}

fn make_start(grant: &str, paused: bool) -> MediaStart {
    MediaStart {
        account: "acc-1".into(),
        grant: StreamGrant::new(grant.into()),
        variant_id: "original".into(),
        position_ms: 0,
        rate: PlaybackRate::R1_0,
        volume: 80,
        muted: false,
        paused,
        audio_track: None,
        subtitle: None,
    }
}

struct FakePauseClock {
    now: AtomicI64,
    wake: Notify,
    armed: AtomicUsize,
}

impl FakePauseClock {
    fn new() -> Self {
        Self {
            now: AtomicI64::new(1_000_000),
            wake: Notify::new(),
            armed: AtomicUsize::new(0),
        }
    }
    fn advance(&self, ms: i64) {
        self.now.fetch_add(ms, Ordering::SeqCst);
        self.wake.notify_waiters();
    }
    /// Number of created (target already captured) 10-minute sleep futures.
    fn armed(&self) -> usize {
        self.armed.load(Ordering::SeqCst)
    }
}

impl PlaybackClock for FakePauseClock {
    fn now_ms(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
}

impl PauseClock for FakePauseClock {
    fn sleep(&self, dur: Duration) -> PinFuture<'_, ()> {
        let target = self.now.load(Ordering::SeqCst) + dur.as_millis() as i64;
        self.armed.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            while self.now.load(Ordering::SeqCst) < target {
                self.wake.notified().await;
            }
        })
    }
}

#[test]
fn failed_start_can_be_retried_with_the_same_key() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        api.fail_initialize_on_call.store(1, Ordering::SeqCst);
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::new(
            api,
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x901)),
            false,
            tx,
        );
        let key = make_key("pb-1", 1);
        assert!(ctrl.start(&key, make_start("g1", false)).await.is_err());
        ctrl.start(&key, make_start("g1", false)).await.unwrap();
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn failed_reconnect_can_be_retried() {
    struct RetryRemote(AtomicUsize);
    impl PlaybackRemote for RetryRemote {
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
            let n = self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { Ok(StreamGrant::new(format!("g-{n}"))) })
        }
    }
    struct StubFilms;
    impl FilmSource for StubFilms {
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
    struct StubHost;
    impl HostActionSink for StubHost {
        fn request<'a>(
            &'a self,
            _: &'a mypikpak_domain::playback::ViewerHostAction,
            _: &'a MediaEntryRef,
            _: &'a SessionKey,
        ) -> PinFuture<'a, Result<bool, DomainError>> {
            Box::pin(async { Ok(true) })
        }
    }
    struct StubOpener;
    impl DefaultAppOpener for StubOpener {
        fn open<'a>(&'a self, _: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>> {
            Box::pin(async { Ok(()) })
        }
    }

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let catalog = include_str!("../../../../specs/providers/pikpak/catalog.json");
        let cap = Arc::new(
            CapabilityService::new(
                catalog,
                &[
                    ("auth.session.login", AdapterKind::Fake),
                    ("media.stream.resolve", AdapterKind::Fake),
                    ("media.stream.refresh", AdapterKind::Fake),
                ],
            )
            .unwrap(),
        );
        let sess = Arc::new(SessionService::new(
            "r3r".into(),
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
            Arc::new(FakePauseClock::new()),
            Arc::new(|| Some("tok".into())),
            sess.clone(),
        ));
        let api = Arc::new(FakeMpvApi::default());
        let (tx, rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x902)),
            false,
            tx,
        ));
        let svc = Arc::new(PlaybackService::new(
            cap,
            sess,
            Arc::new(RetryRemote(AtomicUsize::new(0))),
            Arc::new(StubFilms),
            ctrl.clone(),
            hist,
            Arc::new(StubOpener),
            Arc::new(StubHost),
        ));
        tokio::spawn(run_event_pump(svc.clone(), rx));

        let op = svc
            .open(&sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        api.fail_initialize_on_call.store(2, Ordering::SeqCst);
        api.push_event(
            0,
            QueuedEvent::EndFile {
                reason: 4,
                error: -13,
            },
        );
        // The automatic reconnect attempt calls `initialize` a second time
        // and fails; wait for exactly that before retrying manually, instead
        // of guessing a fixed sleep.
        wait_until_async("automatic reconnect attempted (init call 2)", || {
            api.init_calls.load(Ordering::SeqCst) >= 2
        })
        .await;
        // First reconnect failed; manual refresh retries with the same generation+1 key and succeeds.
        let ok = svc.refresh_stream(&op.key, &sid).await.unwrap();
        svc.close(&ok.key, &sid).await.unwrap();
    });
}

#[test]
fn released_key_cannot_be_started_again() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::new(
            api,
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x903)),
            false,
            tx,
        );
        let key = make_key("pb-rel", 1);
        ctrl.start(&key, make_start("g1", false)).await.unwrap();
        ctrl.release_once(&key).await.unwrap();
        assert_eq!(
            ctrl.start(&key, make_start("g1", false)).await.unwrap_err(),
            DomainError::StaleSession
        );
    });
}

#[test]
fn seen_keys_stay_bounded() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::new(
            api,
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x904)),
            false,
            tx,
        );
        // Four times the bound; ten times as many took two minutes on the CI runner.
        for i in 0..1_000_u64 {
            let key = make_key(&format!("pb-{i}"), 1);
            ctrl.start(&key, make_start("g1", false)).await.unwrap();
            ctrl.release_once(&key).await.unwrap();
        }
        assert!(ctrl.released_key_count() <= 256);
    });
}

#[test]
fn silence_stops_after_ended() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let clock = Arc::new(FakePauseClock::new());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::with_clock(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x905)),
            false,
            clock.clone(),
            tx,
        );
        let key = make_key("pb-end", 1);
        ctrl.start(&key, make_start("g1", false)).await.unwrap();
        api.push_event(
            0,
            QueuedEvent::PropertyFlag {
                name: CString::new("eof-reached").unwrap(),
                val: true,
            },
        );
        wait_until_async("ended pause timer armed", || clock.armed() >= 1).await;
        clock.advance(10 * 60 * 1000 + 1);
        wait_until_async("silence stopped after ten minutes ended", || {
            api.prop_set_seen(0, "audio-stream-silence", "no")
        })
        .await;
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn silence_stops_after_variant_switch_while_paused() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let clock = Arc::new(FakePauseClock::new());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::with_clock(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x906)),
            false,
            clock.clone(),
            tx,
        );
        let key = make_key("pb-sw", 1);
        ctrl.start(&key, make_start("g1", true)).await.unwrap();
        wait_until_async("first pause timer armed", || clock.armed() >= 1).await;
        ctrl.switch_variant(&key, make_start("g2", true))
            .await
            .unwrap();
        wait_until_async("re-armed pause timer", || clock.armed() >= 2).await;
        clock.advance(10 * 60 * 1000 + 1);
        wait_until_async("silence stopped on the swapped-in handle", || {
            api.prop_set_seen(1, "audio-stream-silence", "no")
        })
        .await;
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn only_one_timer_per_slot() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let clock = Arc::new(FakePauseClock::new());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::with_clock(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x907)),
            false,
            clock.clone(),
            tx,
        );
        let key = make_key("pb-one", 1);
        ctrl.start(&key, make_start("g1", true)).await.unwrap();
        ctrl.pause(&key).await.unwrap();
        ctrl.pause(&key).await.unwrap();
        wait_until_async("pause timer armed", || {
            ctrl.active_timer_count() >= 1 && clock.armed() >= 1
        })
        .await;
        // Settle sleep proving a negative: a second timer for the same slot
        // must NOT appear even after the duplicate pauses had time to act.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(ctrl.active_timer_count(), 1);
        ctrl.release_once(&key).await.unwrap();
    });
}

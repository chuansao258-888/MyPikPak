use std::ffi::CString;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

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
    EntryId, MediaCategory, MediaEntryRef, MediaVariant, PlaybackAction, PlaybackEvent,
    PlaybackEventKind, PlaybackFailure, PlaybackPhase, PlaybackState, SessionKey, StreamGrant,
    VariantLabel,
};
use mypikpak_provider_fake::auth::{Account, FakeAuth};
use tokio::sync::mpsc;

use super::fake_ffi::{FakeMpvApi, FakeTrackSpec, QueuedEvent};
use super::waiting::wait_until_async;

pub(super) struct StaticResolver;
impl GrantResolver for StaticResolver {
    fn resolve(&self, _account: &str, grant: &StreamGrant) -> Result<SecretText, DomainError> {
        Ok(SecretText::new(format!(
            "https://cdn.example.invalid/{}.mp4",
            grant.expose()
        )))
    }
}

struct StubClock;
impl PlaybackClock for StubClock {
    fn now_ms(&self) -> i64 {
        2_000_000
    }
}

pub(super) struct R3Remote {
    pub refresh_calls: AtomicUsize,
    pub fail_refresh_after: Mutex<Option<usize>>,
}

impl PlaybackRemote for R3Remote {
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
        let n = self.refresh_calls.fetch_add(1, Ordering::SeqCst) + 1;
        let fail_at = *self.fail_refresh_after.lock().unwrap();
        Box::pin(async move {
            if fail_at == Some(n) {
                return Err(DomainError::NetworkFailed);
            }
            Ok(StreamGrant::new(format!("g-{n}")))
        })
    }
}

struct R3Films;
impl FilmSource for R3Films {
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
        let mk = |id: &str| MediaEntryRef {
            width: None,
            height: None,
            entry_id: EntryId(id.into()),
            entry_name: format!("{id}.mp4"),
            category: MediaCategory::Video,
            parent_id: None,
            size_bytes: None,
            modified_at: None,
        };
        Box::pin(async move {
            Ok(SiblingsPage {
                items: vec![mk("e1"), mk("e2")],
                next_cursor: None,
            })
        })
    }
}

struct R3Host;
impl HostActionSink for R3Host {
    fn request<'a>(
        &'a self,
        _: &'a mypikpak_domain::playback::ViewerHostAction,
        _: &'a MediaEntryRef,
        _: &'a SessionKey,
    ) -> PinFuture<'a, Result<bool, DomainError>> {
        Box::pin(async { Ok(true) })
    }
}

struct R3Opener;
impl DefaultAppOpener for R3Opener {
    fn open<'a>(&'a self, _: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

pub(super) async fn build_r3(
    ctrl: Arc<dyn MediaSessionController>,
    remote: Arc<R3Remote>,
) -> (
    Arc<PlaybackService>,
    Arc<HistoryService>,
    String,
    tempfile::TempDir,
) {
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
        "r3".into(),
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
        remote,
        Arc::new(R3Films),
        ctrl,
        hist.clone(),
        Arc::new(R3Opener),
        Arc::new(R3Host),
    ));
    (svc, hist, sid, dir)
}

#[test]
fn reconnect_keeps_snapshot_and_tracks_of_the_new_key() {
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
            Arc::new(|_| Some(0x801)),
            false,
            tx,
        ));
        let remote = Arc::new(R3Remote {
            refresh_calls: AtomicUsize::new(0),
            fail_refresh_after: Mutex::new(None),
        });
        let (svc, _, sid, _dir) = build_r3(ctrl.clone(), remote).await;
        tokio::spawn(run_event_pump(svc.clone(), rx));

        let op = svc
            .open(&sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        svc.wait_for_siblings("viewer-1").await;
        let mut sub = svc.subscribe_events(&op.key, &sid).await.unwrap();
        api.auto_loaded_on_loadfile.store(false, Ordering::SeqCst);
        api.push_event(
            0,
            QueuedEvent::EndFile {
                reason: 4,
                error: -13,
            },
        );
        // The reconnect player is handle index 1; it appears once the pump
        // has driven the new start far enough to reach the fake. The loaded
        // waiter is registered before `loadfile` is submitted, so pushing
        // FileLoaded after the command appears cannot miss the waiter, and
        // the per-handle queue keeps these events in FIFO order.
        wait_until_async("reconnect handle created", || api.handles_count() >= 2).await;
        wait_until_async("reconnect loadfile submitted", || {
            api.command_seen(1, "loadfile")
        })
        .await;
        api.push_event(
            1,
            QueuedEvent::PropertyDouble {
                name: CString::new("duration").unwrap(),
                val: 90.0,
            },
        );
        api.push_event(
            1,
            QueuedEvent::Tracks {
                items: vec![FakeTrackSpec {
                    id: "1".into(),
                    kind: "audio".into(),
                    title: "JP".into(),
                    lang: Some("jpn".into()),
                    selected: true,
                    external: false,
                }],
            },
        );
        api.push_event(1, QueuedEvent::FileLoaded);

        let mut saw_tracks = false;
        wait_until_async("new-key TracksChanged reaches the subscriber", || {
            while let Ok(ev) = sub.try_recv() {
                if ev.session.generation == 2
                    && ev.kind == PlaybackEventKind::TracksChanged
                    && ev
                        .tracks
                        .is_some_and(|t| t.len() == 1 && t[0].label == "JP")
                {
                    saw_tracks = true;
                }
            }
            saw_tracks
        })
        .await;
        assert!(
            saw_tracks,
            "reconnect dropped new-key TracksChanged snapshot"
        );
        assert_eq!(svc.stale_event_count(), 0);
        svc.close(
            &SessionKey {
                generation: 2,
                ..op.key
            },
            &sid,
        )
        .await
        .unwrap();
    });
}

#[test]
fn failed_during_step_reconnects_once() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        struct FailDuringStepCtrl(
            mpsc::UnboundedSender<PlaybackEvent>,
            Arc<std::sync::OnceLock<Arc<PlaybackService>>>,
        );
        impl MediaSessionController for FailDuringStepCtrl {
            fn start<'a>(
                &'a self,
                k: &'a SessionKey,
                _: MediaStart,
            ) -> PinFuture<'a, Result<(), DomainError>> {
                let k = k.clone();
                Box::pin(async move {
                    if k.generation == 2 {
                        let _ = self.0.send(PlaybackEvent {
                            session: k.clone(),
                            kind: PlaybackEventKind::Failed,
                            state: Some(PlaybackState {
                                phase: PlaybackPhase::Failed(PlaybackFailure::LinkExpired),
                                ..Default::default()
                            }),
                            position_ms: None,
                            tracks: None,
                            film: None,
                        });
                        // Deterministic in-flight guarantee instead of the old
                        // 30 ms sleep: the sentinel tick (impossible generation)
                        // is counted stale by the pump only after it has taken
                        // and synchronously applied the Failed event, so the
                        // scenario really is "Failed during step" (a starved
                        // runtime could otherwise flip the reconnect order).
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
                        wait_until_async("pump buffered the Failed event", move || {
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
        let ctrl = Arc::new(FailDuringStepCtrl(tx, svc_slot.clone()));
        let remote = Arc::new(R3Remote {
            refresh_calls: AtomicUsize::new(0),
            fail_refresh_after: Mutex::new(None),
        });
        let (svc, _, sid, _dir) = build_r3(ctrl, remote.clone()).await;
        let _ = svc_slot.set(svc.clone());
        tokio::spawn(run_event_pump(svc.clone(), rx));

        let op = svc
            .open(&sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        svc.wait_for_siblings("viewer-1").await;
        let _step_res = svc
            .control(&op.key, &sid, PlaybackAction::StepNext)
            .await
            .unwrap();
        assert_eq!(remote.refresh_calls.load(Ordering::SeqCst), 3);
    });
}

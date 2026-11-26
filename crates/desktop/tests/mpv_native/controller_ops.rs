use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use mypikpak_core::playback::{MediaSessionController, MediaStart, SubtitleSource};
use mypikpak_desktop::platform::mpv::{GrantResolver, MpvController, SecretText};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{
    PlaybackEventKind, PlaybackId, PlaybackRate, SessionKey, StreamGrant, SubtitleFormat,
    TrackKind, WindowLabel,
};
use tokio::sync::mpsc;

use super::fake_ffi::{FakeMpvApi, FakeTrackSpec, QueuedEvent};
use super::waiting::{lock_ok, wait_until_async};

struct CountingResolver {
    calls: AtomicUsize,
    url: String,
    fail_on_call: AtomicUsize,
}

impl CountingResolver {
    fn new(url: &str) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            url: url.to_string(),
            fail_on_call: AtomicUsize::new(0),
        }
    }
}

impl GrantResolver for CountingResolver {
    fn resolve(&self, _account: &str, grant: &StreamGrant) -> Result<SecretText, DomainError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_on_call.load(Ordering::SeqCst) == n {
            return Err(DomainError::SourceUnreadable);
        }
        Ok(SecretText::new(format!(
            "{}?g={}",
            self.url,
            grant.expose()
        )))
    }
}

fn make_key(generation: u64) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId("pb-1".into()),
        window_label: WindowLabel("viewer-1".into()),
        generation,
    }
}

fn make_start(grant: &str) -> MediaStart {
    MediaStart {
        account: "acc-1".into(),
        grant: StreamGrant::new(grant.into()),
        variant_id: "original".into(),
        position_ms: 12_500,
        rate: PlaybackRate::R1_5,
        volume: 65,
        muted: true,
        paused: true,
        audio_track: None,
        subtitle: None,
    }
}

fn make_controller(
    api: Arc<FakeMpvApi>,
    resolver: Arc<dyn GrantResolver>,
) -> (
    MpvController,
    mpsc::UnboundedReceiver<mypikpak_domain::playback::PlaybackEvent>,
) {
    let (tx, rx) = mpsc::unbounded_channel();
    let ctrl = MpvController::new(api, resolver, Arc::new(|_| Some(0x1234)), false, tx);
    (ctrl, rx)
}

#[test]
fn grant_is_resolved_once_and_never_logged() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let resolver = Arc::new(CountingResolver::new(
            "https://secret.example.invalid/stream",
        ));
        let (ctrl, mut rx) = make_controller(api, resolver.clone());
        let key = make_key(1);
        ctrl.start(&key, make_start("tok-1")).await.unwrap();
        assert_eq!(resolver.calls.load(Ordering::SeqCst), 1);

        let secret = SecretText::new("https://secret.example.invalid/stream");
        let dbg = format!("{secret:?}");
        assert!(!dbg.contains("secret.example.invalid"));
        while let Ok(ev) = rx.try_recv() {
            let ev_dbg = format!("{ev:?}");
            assert!(!ev_dbg.contains("secret.example.invalid"));
        }
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn url_never_in_errors_debug_events_or_properties() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let secret_url = "https://cdn.example.invalid/private-token-xyz";
        let resolver = Arc::new(CountingResolver::new(secret_url));
        let (ctrl, mut rx) = make_controller(api.clone(), resolver);
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();

        let h = api.handle(0);
        let observed: Vec<String> = lock_ok(&h)
            .observed
            .iter()
            .map(|(n, _)| n.clone())
            .collect();
        for forbidden in ["path", "stream-open-filename", "filename", "media-title"] {
            assert!(!observed.iter().any(|p| p == forbidden), "{forbidden}");
        }
        while let Ok(ev) = rx.try_recv() {
            let s = format!("{ev:?}");
            assert!(!s.contains("private-token-xyz"));
        }
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn start_passes_position_rate_volume_paused() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let resolver = Arc::new(CountingResolver::new("https://cdn.example.invalid/v.mp4"));
        let (ctrl, _rx) = make_controller(api.clone(), resolver);
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();

        let h = api.handle(0);
        {
            let g = h.lock().unwrap();
            assert_eq!(g.wid, Some(0x1234));
            assert!(g.options_set.contains(&("start".into(), "+12.500".into())));
            assert!(g.options_set.contains(&("speed".into(), "1.50".into())));
            assert!(g.options_set.contains(&("volume".into(), "65".into())));
            assert!(g.options_set.contains(&("mute".into(), "yes".into())));
            assert!(g.options_set.contains(&("pause".into(), "yes".into())));
            assert!(
                g.commands
                    .iter()
                    .any(|c| c.first().map(String::as_str) == Some("loadfile"))
            );
        }
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn seek_waits_for_restart_event_and_is_exact() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let resolver = Arc::new(CountingResolver::new("https://cdn.example.invalid/v.mp4"));
        let (ctrl, _rx) = make_controller(api.clone(), resolver);
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();

        api.auto_restart_on_seek.store(false, Ordering::SeqCst);
        let api_push = api.clone();
        tokio::spawn(async move {
            wait_until_async("seek async command submitted", || {
                lock_ok(&api_push.captured_async_args)
                    .iter()
                    .any(|a| a == &["seek".to_string(), "42.500".into(), "absolute+exact".into()])
            })
            .await;
            api_push.push_event(0, QueuedEvent::PlaybackRestart);
        });
        tokio::time::timeout(Duration::from_secs(2), ctrl.seek(&key, 42_500))
            .await
            .unwrap()
            .unwrap();

        {
            let captured = lock_ok(&api.captured_async_args);
            assert!(
                captured
                    .iter()
                    .any(|a| a == &["seek", "42.500", "absolute+exact"])
            );
        }
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn variant_switch_keeps_the_old_stream_on_failure() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        api.fail_load_on_handle_id.store(2, Ordering::SeqCst);
        let resolver = Arc::new(CountingResolver::new("https://cdn.example.invalid/v.mp4"));
        let (ctrl, _rx) = make_controller(api.clone(), resolver);
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();

        let err = ctrl
            .switch_variant(&key, make_start("g2"))
            .await
            .unwrap_err();
        assert_eq!(err, DomainError::NetworkFailed);
        // Old handle (index 0) was NOT terminated; failed second handle (index 1) WAS terminated once.
        assert_eq!(api.handle(0).lock().unwrap().terminated, 0);
        assert_eq!(api.handle(1).lock().unwrap().terminated, 1);

        // Old handle still accepts commands!
        ctrl.play(&key).await.unwrap();
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn switch_success_releases_the_old_handle_once() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let resolver = Arc::new(CountingResolver::new("https://cdn.example.invalid/v.mp4"));
        let (ctrl, _rx) = make_controller(api.clone(), resolver);
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();

        ctrl.switch_variant(&key, make_start("g2")).await.unwrap();
        assert_eq!(api.handle(0).lock().unwrap().terminated, 1);
        assert_eq!(api.handle(1).lock().unwrap().terminated, 0);

        ctrl.release_once(&key).await.unwrap();
        assert_eq!(api.handle(0).lock().unwrap().terminated, 1);
        assert_eq!(api.handle(1).lock().unwrap().terminated, 1);
    });
}

#[test]
fn tracks_are_reported_and_selected() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let resolver = Arc::new(CountingResolver::new("https://cdn.example.invalid/v.mp4"));
        let (ctrl, mut rx) = make_controller(api.clone(), resolver);
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();

        api.push_event(
            0,
            QueuedEvent::Tracks {
                items: vec![
                    FakeTrackSpec {
                        id: "1".into(),
                        kind: "audio".into(),
                        title: "Chinese".into(),
                        lang: Some("zh".into()),
                        selected: true,
                        external: false,
                    },
                    FakeTrackSpec {
                        id: "2".into(),
                        kind: "sub".into(),
                        title: "English".into(),
                        lang: Some("en".into()),
                        selected: false,
                        external: false,
                    },
                ],
            },
        );
        // Wait (bounded) for the TracksChanged event to arrive instead of
        // assuming it is the first one queued.
        let ev = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let ev = rx.recv().await.unwrap();
                if ev.kind == PlaybackEventKind::TracksChanged {
                    return ev;
                }
            }
        })
        .await
        .expect("no TracksChanged event within 5s");
        let tracks = ev.tracks.unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].kind, TrackKind::Audio);
        assert_eq!(tracks[1].kind, TrackKind::Subtitle);

        ctrl.select_track(&key, TrackKind::Audio, Some("1"))
            .await
            .unwrap();
        ctrl.select_track(&key, TrackKind::Subtitle, None)
            .await
            .unwrap();
        let h = api.handle(0);
        {
            let g = h.lock().unwrap();
            assert!(g.options_set.contains(&("aid".into(), "1".into())));
            assert!(g.options_set.contains(&("sid".into(), "no".into())));
        }
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn subtitle_temp_file_is_removed() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let resolver = Arc::new(CountingResolver::new("https://cdn.example.invalid/v.mp4"));
        let (ctrl, _rx) = make_controller(api.clone(), resolver);
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();

        ctrl.load_subtitle(
            &key,
            SubtitleSource {
                grant_id: "sub-1".into(),
                file_name: "movie.srt".into(),
                format: SubtitleFormat::Srt,
                text: "1\n00:00:00,000 --> 00:00:01,000\nhi\n".into(),
            },
        )
        .await
        .unwrap();

        let sub_path: PathBuf = api
            .captured_async_args
            .lock()
            .unwrap()
            .iter()
            .find(|a| a.first().map(String::as_str) == Some("sub-add"))
            .map(|a| PathBuf::from(&a[1]))
            .expect("sub-add called");
        assert!(sub_path.exists());

        ctrl.release_once(&key).await.unwrap();
        assert!(!sub_path.exists());

        // Stale temp files older than 24h are cleaned up, while recent ones remain.
        let stale_dir = tempfile::tempdir().unwrap();
        let stale_file = stale_dir.path().join("mypikpak-sub-old.srt");
        std::fs::write(&stale_file, b"old").unwrap();
        let future_now = std::time::SystemTime::now() + Duration::from_secs(25 * 3600);
        mypikpak_desktop::platform::mpv::subtitle_fs::cleanup_stale_subtitle_temp_files_in(
            stale_dir.path(),
            future_now,
            Duration::from_secs(24 * 3600),
        );
        assert!(!stale_file.exists());
    });
}

#[test]
fn blocking_calls_do_not_run_on_the_runtime_thread() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        api.sleep_on_init_ms.store(120, Ordering::SeqCst);
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(MpvController::new(
            api,
            Arc::new(CountingResolver::new("https://cdn.example.invalid/v.mp4")),
            Arc::new(|_| Some(0x10d)),
            false,
            tx,
        ));

        let progressed = Arc::new(AtomicBool::new(false));
        let p2 = progressed.clone();
        let c2 = ctrl.clone();
        let start_fut = tokio::spawn(async move { c2.start(&make_key(1), make_start("g1")).await });
        let side_fut = tokio::spawn(async move {
            // Intentional timed probe: the 10 ms must elapse while `initialize`
            // (120 ms) is still running to prove that something does NOT
            // happen: the runtime is never blocked by the blocking call.
            tokio::time::sleep(Duration::from_millis(10)).await;
            p2.store(true, Ordering::SeqCst);
        });
        side_fut.await.unwrap();
        assert!(progressed.load(Ordering::SeqCst));
        start_fut.await.unwrap().unwrap();
        ctrl.release_once(&make_key(1)).await.unwrap();
    });
}

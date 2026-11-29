//! M8-R98-A: the mpv event hook (`platform/mpv/events.rs`) reports this
//! player's first `PLAYBACK_RESTART` — or an `END_FILE` error/EOF before any
//! restart — exactly once to the wiring-installed reveal notification, which
//! carries the session's window label. The window layer decides visibility;
//! the mpv layer never learns about windows.

use std::os::raw::c_int;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mypikpak_core::playback::MediaSessionController;
use mypikpak_desktop::platform::mpv::ffi::MPV_END_FILE_REASON_ERROR;
use mypikpak_desktop::platform::mpv::{GrantResolver, MpvController, SecretText};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{PlaybackId, PlaybackRate, SessionKey, StreamGrant, WindowLabel};
use tokio::sync::mpsc;

use super::fake_ffi::{FakeMpvApi, QueuedEvent};

const LABEL: &str = "viewer-1";
const LOCAL_URL: &str = "file:///C:/media/demo.mp4";

fn make_key(generation: u64) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId("p-1".into()),
        window_label: WindowLabel(LABEL.into()),
        generation,
    }
}

struct LocalResolver;

impl GrantResolver for LocalResolver {
    fn resolve(&self, _account: &str, _grant: &StreamGrant) -> Result<SecretText, DomainError> {
        Ok(SecretText::new(LOCAL_URL.to_owned()))
    }
}

fn make_start() -> mypikpak_core::playback::MediaStart {
    mypikpak_core::playback::MediaStart {
        account: "acc-1".into(),
        grant: StreamGrant::new("tok-1".into()),
        variant_id: "original".into(),
        position_ms: 0,
        rate: PlaybackRate::R1_0,
        volume: 50,
        muted: true,
        paused: false,
        audio_track: None,
        subtitle: None,
    }
}

fn wait_until(deadline: Duration, cond: impl Fn() -> bool) -> bool {
    let end = Instant::now() + deadline;
    while Instant::now() < end {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn scenario(
    body: impl FnOnce(Arc<FakeMpvApi>, Arc<MpvController>, Arc<Mutex<Vec<(String, bool)>>>),
) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(MpvController::new(
            api.clone(),
            Arc::new(LocalResolver),
            Arc::new(|_| Some(0x1234_u64)),
            true,
            tx,
        ));
        let seen: Arc<Mutex<Vec<(String, bool)>>> = Arc::new(Mutex::new(Vec::new()));
        let s2 = seen.clone();
        // The wiring installs the notification like `build_playback_services`:
        // (label, got_first_frame) -> ViewerWindows reveal call.
        ctrl.set_reveal_hook(Arc::new(move |label: &str, got_first_frame| {
            s2.lock().unwrap().push((label.to_owned(), got_first_frame));
        }));
        ctrl.start(&make_key(1), make_start()).await.unwrap();
        body(api, ctrl.clone(), seen);
        let _ = ctrl.release_once(&make_key(1)).await;
    });
}

#[test]
fn the_first_playback_restart_reveals_the_open_once() {
    scenario(|api, _ctrl, seen| {
        assert!(seen.lock().unwrap().is_empty(), "no frame yet");
        api.push_event(0, QueuedEvent::PlaybackRestart);
        assert!(
            wait_until(Duration::from_secs(2), || seen.lock().unwrap().len() == 1),
            "the first PLAYBACK_RESTART never reached the reveal hook"
        );
        assert_eq!(*seen.lock().unwrap(), vec![(LABEL.to_owned(), true)]);

        // Later restarts of the same player (seek, resume) never re-reveal.
        api.push_event(0, QueuedEvent::PlaybackRestart);
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(seen.lock().unwrap().len(), 1);
    });
}

#[test]
fn a_file_loaded_mark_is_not_a_reveal() {
    scenario(|api, _ctrl, seen| {
        api.push_event(0, QueuedEvent::FileLoaded);
        std::thread::sleep(Duration::from_millis(120));
        assert!(
            seen.lock().unwrap().is_empty(),
            "FILE_LOADED alone must not reveal; the window waits for the first frame"
        );
    });
}

#[test]
fn an_end_file_error_before_any_restart_reveals_with_the_error_signal() {
    let reason: c_int = MPV_END_FILE_REASON_ERROR;
    scenario(|api, _ctrl, seen| {
        api.push_event(0, QueuedEvent::EndFile { reason, error: -5 });
        assert!(
            wait_until(Duration::from_secs(2), || !seen.lock().unwrap().is_empty()),
            "END_FILE(error) never reached the reveal hook"
        );
        assert_eq!(*seen.lock().unwrap(), vec![(LABEL.to_owned(), false)]);
    });
}

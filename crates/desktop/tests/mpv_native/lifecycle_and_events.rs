use std::ffi::CString;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mypikpak_core::playback::{MediaSessionController, MediaStart};
use mypikpak_desktop::platform::mpv::ffi::{
    MPV_ERROR_LOADING_FAILED, MPV_ERROR_NOTHING_TO_PLAY, MPV_ERROR_UNKNOWN_FORMAT,
    MPV_ERROR_UNSUPPORTED,
};
use mypikpak_desktop::platform::mpv::player::{Player, fixed_options};
use mypikpak_desktop::platform::mpv::{GrantResolver, MpvController, SecretText, map_mpv_failure};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{
    PlaybackEventKind, PlaybackFailure, PlaybackId, PlaybackPhase, PlaybackRate, SessionKey,
    StreamGrant, TrackKind, WindowLabel,
};
use tokio::sync::mpsc;

use super::fake_ffi::{FakeMpvApi, QueuedEvent};
use super::waiting::{lock_ok, wait_until};

struct StaticResolver;
impl GrantResolver for StaticResolver {
    fn resolve(&self, _account: &str, _grant: &StreamGrant) -> Result<SecretText, DomainError> {
        Ok(SecretText::new("https://cdn.example.invalid/stream.mp4"))
    }
}

fn make_key() -> SessionKey {
    SessionKey {
        playback_id: PlaybackId("pb-life".into()),
        window_label: WindowLabel("viewer-1".into()),
        generation: 1,
    }
}

fn make_start() -> MediaStart {
    MediaStart {
        account: "acc".into(),
        grant: StreamGrant::new("g".into()),
        variant_id: "original".into(),
        position_ms: 0,
        rate: PlaybackRate::R1_0,
        volume: 100,
        muted: false,
        paused: false,
        audio_track: None,
        subtitle: None,
    }
}

#[test]
fn commands_after_release_return_error() {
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
            Arc::new(|_| Some(0x1111)),
            false,
            tx,
        );
        let key = make_key();
        ctrl.start(&key, make_start()).await.unwrap();
        ctrl.release_once(&key).await.unwrap();

        assert!(ctrl.play(&key).await.is_err());
        assert!(ctrl.pause(&key).await.is_err());
        assert!(ctrl.seek(&key, 1000).await.is_err());
        assert!(ctrl.set_rate(&key, PlaybackRate::R1_5).await.is_err());
        assert!(ctrl.set_volume(&key, 50, false).await.is_err());
        assert!(
            ctrl.select_track(&key, TrackKind::Audio, None)
                .await
                .is_err()
        );
    });
}

#[test]
fn release_is_exactly_once_and_joins_the_thread() {
    let api = Arc::new(FakeMpvApi::default());
    let player = Player::new(api.clone(), &fixed_options(false), 0x2222, Arc::new(|_| {})).unwrap();
    player.close().unwrap();
    player.close().unwrap();
    assert_eq!(player.terminate_calls(), 1);
    assert_eq!(api.terminate_calls.load(Ordering::SeqCst), 1);
    assert!(player.event_thread_joined());
    assert!(player.is_closed());
}

#[test]
fn terminate_is_never_called_inside_the_event_wait() {
    let api = Arc::new(FakeMpvApi::default());
    let player = Player::new(api.clone(), &fixed_options(false), 0x3333, Arc::new(|_| {})).unwrap();
    wait_until("event thread entered wait_event", || player.in_wait_event());
    player.close().unwrap();
    assert!(!api.terminate_while_waiting.load(Ordering::SeqCst));
    assert!(!player.in_wait_event());
}

#[test]
fn async_arguments_live_until_the_reply() {
    let api = Arc::new(FakeMpvApi::default());
    api.auto_reply_async.store(false, Ordering::SeqCst);
    let player = Arc::new(
        Player::new(api.clone(), &fixed_options(false), 0x4444, Arc::new(|_| {})).unwrap(),
    );
    let p2 = player.clone();
    let handle = std::thread::spawn(move || {
        p2.command_async(&["seek", "5.000", "absolute+exact"], Duration::from_secs(2))
    });
    wait_until("async command submitted", || {
        api.snapshot(0, |g| !g.async_commands.is_empty())
    });
    let ud = api.snapshot(0, |g| g.async_commands[0].0);
    api.push_event(
        0,
        QueuedEvent::CommandReply {
            userdata: ud,
            error: 0,
        },
    );
    handle.join().unwrap().unwrap();
    assert_eq!(
        lock_ok(&api.captured_async_args)[0],
        vec!["seek", "5.000", "absolute+exact"]
    );
    player.close().unwrap();
}

#[test]
fn events_reach_core_without_waiting() {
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
            Arc::new(|_| Some(0x5555)),
            false,
            tx,
        );
        let key = make_key();
        ctrl.start(&key, make_start()).await.unwrap();
        api.push_event(
            0,
            QueuedEvent::PropertyDouble {
                name: CString::new("time-pos").unwrap(),
                val: 3.5,
            },
        );
        let ev = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ev.kind, PlaybackEventKind::PositionTick);
        assert_eq!(ev.position_ms, Some(3500));
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn controller_never_waits_for_core() {
    let api = Arc::new(FakeMpvApi::default());
    let (tx, _rx_dropped_or_unpolled) = mpsc::unbounded_channel();
    let forwarded = Arc::new(AtomicBool::new(false));
    let f2 = forwarded.clone();
    let player = Player::new(
        api.clone(),
        &fixed_options(false),
        0x6666,
        Arc::new(move |ev| {
            let _ = tx.send(ev);
            f2.store(true, Ordering::SeqCst);
        }),
    )
    .unwrap();
    api.push_event(
        0,
        QueuedEvent::PropertyDouble {
            name: CString::new("time-pos").unwrap(),
            val: 1.0,
        },
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !forwarded.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(forwarded.load(Ordering::SeqCst));
    player.close().unwrap();
}

#[test]
fn failure_mapping_table() {
    // Network source (is_local_file = false)
    assert_eq!(
        map_mpv_failure(MPV_ERROR_LOADING_FAILED, false),
        PlaybackFailure::LinkExpired
    );
    assert_eq!(map_mpv_failure(0, false), PlaybackFailure::LinkExpired);
    assert_eq!(
        map_mpv_failure(MPV_ERROR_UNKNOWN_FORMAT, false),
        PlaybackFailure::MediaUnavailable
    );
    assert_eq!(
        map_mpv_failure(MPV_ERROR_NOTHING_TO_PLAY, false),
        PlaybackFailure::MediaUnavailable
    );
    assert_eq!(
        map_mpv_failure(MPV_ERROR_UNSUPPORTED, false),
        PlaybackFailure::MediaUnavailable
    );
    // Local file source (is_local_file = true): always MediaUnavailable
    assert_eq!(
        map_mpv_failure(MPV_ERROR_LOADING_FAILED, true),
        PlaybackFailure::MediaUnavailable
    );
    assert_eq!(map_mpv_failure(0, true), PlaybackFailure::MediaUnavailable);
}

#[test]
fn ended_and_eof_rules() {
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
            Arc::new(|_| Some(0x7777)),
            false,
            tx,
        );
        let key = make_key();
        ctrl.start(&key, make_start()).await.unwrap();
        while rx.try_recv().is_ok() {}

        // STOP (reason 2) must NOT emit Ended or Failed.
        api.push_event(
            0,
            QueuedEvent::EndFile {
                reason: 2,
                error: 0,
            },
        );
        // EOF (reason 0) MUST emit Ended.
        api.push_event(
            0,
            QueuedEvent::EndFile {
                reason: 0,
                error: 0,
            },
        );
        let ev = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ev.kind, PlaybackEventKind::StateChanged);
        assert_eq!(ev.state.unwrap().phase, PlaybackPhase::Ended);

        // eof-reached=true property also emits Ended.
        api.push_event(
            0,
            QueuedEvent::PropertyFlag {
                name: CString::new("eof-reached").unwrap(),
                val: true,
            },
        );
        let ev2 = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ev2.state.unwrap().phase, PlaybackPhase::Ended);
        ctrl.release_once(&key).await.unwrap();
    });
}

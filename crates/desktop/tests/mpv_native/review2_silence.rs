use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::Duration;

use mypikpak_core::playback::{MediaSessionController, MediaStart, PinFuture};
use mypikpak_desktop::platform::mpv::swap::PauseClock;
use mypikpak_desktop::platform::mpv::{GrantResolver, MpvController, SecretText, fixed_options};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{PlaybackId, PlaybackRate, SessionKey, StreamGrant, WindowLabel};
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
    /// Tests advance the clock only once the expected timer is armed, so the
    /// target is computed strictly before the advance.
    fn armed(&self) -> usize {
        self.armed.load(Ordering::SeqCst)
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
fn sessions_map_is_empty_after_release() {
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
            Arc::new(|_| Some(0x505)),
            false,
            tx,
        );
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();
        assert_eq!(ctrl.session_count(), 1);
        ctrl.release_once(&key).await.unwrap();
        assert_eq!(ctrl.session_count(), 0);
        assert_eq!(
            ctrl.start(&key, make_start("g1")).await.unwrap_err(),
            DomainError::StaleSession
        );
    });
}

#[test]
fn silence_is_on_by_default() {
    let opts: BTreeMap<&str, &str> = fixed_options(false).into_iter().collect();
    assert_eq!(opts.get("audio-stream-silence").copied(), Some("yes"));
}

#[test]
fn silence_stops_after_ten_minutes_of_pause() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        api.emit_pause_on_set.store(true, Ordering::SeqCst);
        let clock = Arc::new(FakePauseClock::new());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::with_clock(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x606)),
            false,
            clock.clone(),
            tx,
        );
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();
        api.push_event(0, QueuedEvent::PlaybackRestart);
        ctrl.pause(&key).await.unwrap();
        wait_until_async("pause timer armed", || clock.armed() >= 1).await;
        clock.advance(10 * 60 * 1000 + 1);
        wait_until_async("silence stopped after ten minutes paused", || {
            api.prop_set_seen(0, "audio-stream-silence", "no")
        })
        .await;
        let props = api.snapshot(0, |g| g.options_set.clone());
        assert!(
            props
                .iter()
                .any(|(k, v)| k == "audio-stream-silence" && v == "no")
        );
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn resume_turns_it_on_again() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        api.emit_pause_on_set.store(true, Ordering::SeqCst);
        let clock = Arc::new(FakePauseClock::new());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::with_clock(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x707)),
            false,
            clock.clone(),
            tx,
        );
        let key = make_key(1);
        ctrl.start(&key, make_start("g1")).await.unwrap();
        api.push_event(0, QueuedEvent::PlaybackRestart);
        ctrl.pause(&key).await.unwrap();
        wait_until_async("pause timer armed", || clock.armed() >= 1).await;
        clock.advance(10 * 60 * 1000 + 1);
        wait_until_async("silence stopped after ten minutes paused", || {
            api.prop_set_seen(0, "audio-stream-silence", "no")
        })
        .await;
        ctrl.play(&key).await.unwrap();
        let props = api.snapshot(0, |g| g.options_set.clone());
        assert!(
            props.last().is_some_and(|(k, v)| k == "pause" && v == "no")
                && props
                    .iter()
                    .any(|(k, v)| k == "audio-stream-silence" && v == "yes")
        );
        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn variant_switch_after_silence_stopped_rearms() {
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
            Arc::new(|_| Some(0x708)),
            false,
            clock.clone(),
            tx,
        );
        let key = make_key(1);
        let mut paused_start = make_start("g1");
        paused_start.paused = true;
        ctrl.start(&key, paused_start).await.unwrap();
        wait_until_async("first pause timer armed", || clock.armed() >= 1).await;
        clock.advance(10 * 60 * 1000 + 1);
        wait_until_async("silence stopped on the old handle", || {
            api.prop_set_seen(0, "audio-stream-silence", "no")
        })
        .await;

        let mut sw_start = make_start("g2");
        sw_start.paused = true;
        ctrl.switch_variant(&key, sw_start).await.unwrap();
        // No sleep is needed for this negative check: the new timer's target
        // is computed from the already-advanced clock, so silence cannot stop
        // on handle 1 before the second advance below.
        assert!(
            !api.prop_set_seen(1, "audio-stream-silence", "no"),
            "silence stopped on the candidate before its ten minutes elapsed"
        );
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
fn expiry_racing_with_play_ends_with_silence_on() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let clock = Arc::new(FakePauseClock::new());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(MpvController::with_clock(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x709)),
            false,
            clock.clone(),
            tx,
        ));
        for round in 0..20_u64 {
            let key = SessionKey {
                playback_id: PlaybackId(format!("pb-race-{round}")),
                window_label: WindowLabel("viewer-1".into()),
                generation: 1,
            };
            let mut st = make_start("g1");
            st.paused = true;
            ctrl.start(&key, st).await.unwrap();
            let c2 = clock.clone();
            let ctrl2 = ctrl.clone();
            let k2 = key.clone();
            let t_exp = tokio::spawn(async move {
                c2.advance(10 * 60 * 1000 + 1);
            });
            let t_play = tokio::spawn(async move {
                if round % 2 == 1 {
                    tokio::task::yield_now().await;
                }
                ctrl2.play(&k2).await.unwrap();
            });
            let _ = tokio::join!(t_exp, t_play);
            // Deliberate settle sleep proving a negative: give a concurrently
            // expiring silence timer time to write "no" so the final
            // audio-stream-silence value must still be "yes" below.
            tokio::time::sleep(Duration::from_millis(50)).await;
            let last_silence = api
                .snapshot(round as usize, |g| g.options_set.clone())
                .iter()
                .rev()
                .find(|(k, _)| k == "audio-stream-silence")
                .map(|(_, v)| v.clone());
            assert_eq!(
                last_silence.as_deref(),
                Some("yes"),
                "round {round} ended with silence {last_silence:?}"
            );
            ctrl.release_once(&key).await.unwrap();
        }
    });
}

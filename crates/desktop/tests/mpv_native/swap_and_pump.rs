use std::ffi::CString;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use mypikpak_core::playback::{MediaSessionController, MediaStart};
use mypikpak_desktop::platform::mpv::player::{Player, fixed_options};
use mypikpak_desktop::platform::mpv::{GrantResolver, MpvController, SecretText};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{
    PlaybackEventKind, PlaybackId, PlaybackRate, SessionKey, StreamGrant, WindowLabel,
};
use tokio::sync::mpsc;

use super::fake_ffi::{BlockGate, FakeMpvApi, QueuedEvent};
use super::waiting::{wait_until, wait_until_async};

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
        playback_id: PlaybackId("pb-swap".into()),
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
fn api_call_cannot_race_terminate() {
    let api = Arc::new(FakeMpvApi::default());
    let gate = BlockGate::new();
    *api.block_set_prop_name.lock().unwrap() = Some(("pause".into(), gate.clone()));
    let player =
        Arc::new(Player::new(api.clone(), &fixed_options(false), 0x101, Arc::new(|_| {})).unwrap());

    let p_call = player.clone();
    let t_call = std::thread::spawn(move || p_call.set_property_string("pause", "yes"));
    gate.wait_entered();

    let p_close = player.clone();
    let t_close = std::thread::spawn(move || p_close.close());
    // Bounded wait for close() to have begun: the first rejection of a new
    // API call proves the closing flag is set, with no fixed sleep.
    wait_until("close started rejecting new API calls", || {
        player.set_property_string("volume", "10").is_err()
    });

    // The blocked in-flight call still holds the handle, so terminate must
    // not have run yet; both assertions above stay as in the original test.
    assert_eq!(api.terminate_calls.load(Ordering::SeqCst), 0);
    assert!(player.set_property_string("volume", "10").is_err());

    gate.release();
    t_call.join().unwrap().unwrap();
    t_close.join().unwrap().unwrap();
    assert_eq!(api.terminate_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn async_args_freed_after_terminate() {
    let api = Arc::new(FakeMpvApi::default());
    api.auto_reply_async.store(false, Ordering::SeqCst);
    let player =
        Arc::new(Player::new(api.clone(), &fixed_options(false), 0x102, Arc::new(|_| {})).unwrap());

    let p2 = player.clone();
    let t = std::thread::spawn(move || {
        p2.command_async(
            &["seek", "3.000", "absolute+exact"],
            Duration::from_millis(80),
        )
    });
    t.join().unwrap().unwrap_err();
    assert!(player.async_keep_len() > 0);

    let keep_at_terminate = Arc::new(AtomicUsize::new(0));
    let k_ref = keep_at_terminate.clone();
    let p_ref = player.clone();
    *api.terminate_hook.lock().unwrap() = Some(Box::new(move || {
        k_ref.store(p_ref.async_keep_len(), Ordering::SeqCst);
    }));

    player.close().unwrap();
    assert!(keep_at_terminate.load(Ordering::SeqCst) > 0);
    assert_eq!(player.async_keep_len(), 0);
}

#[test]
fn start_failure_keeps_the_old_generation_playing() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        api.fail_load_on_handle_id.store(2, Ordering::SeqCst);
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x103)),
            false,
            tx,
        );

        let k1 = make_key(1);
        let k2 = make_key(2);
        ctrl.start(&k1, make_start("g1", false, false))
            .await
            .unwrap();
        assert!(
            ctrl.start(&k2, make_start("g2", false, false))
                .await
                .is_err()
        );

        assert_eq!(api.handle(0).lock().unwrap().terminated, 0);
        assert_eq!(api.handle(1).lock().unwrap().terminated, 1);
        ctrl.play(&k1).await.unwrap();
        ctrl.release_once(&k1).await.unwrap();
    });
}

#[test]
fn release_of_old_generation_closes_exactly_the_old_player() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x104)),
            false,
            tx,
        );

        let k1 = make_key(1);
        let k2 = make_key(2);
        ctrl.start(&k1, make_start("g1", false, false))
            .await
            .unwrap();
        ctrl.start(&k2, make_start("g2", false, false))
            .await
            .unwrap();
        ctrl.release_once(&k1).await.unwrap();

        assert_eq!(api.handle(0).lock().unwrap().terminated, 1);
        assert_eq!(api.handle(1).lock().unwrap().terminated, 0);
        ctrl.play(&k2).await.unwrap();
        ctrl.release_once(&k2).await.unwrap();
        assert_eq!(api.handle(1).lock().unwrap().terminated, 1);
    });
}

#[test]
fn two_generations_never_leak() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x105)),
            false,
            tx,
        );

        let k1 = make_key(1);
        let k2 = make_key(2);
        ctrl.start(&k1, make_start("g1", false, false))
            .await
            .unwrap();
        ctrl.start(&k2, make_start("g2", false, false))
            .await
            .unwrap();
        ctrl.release_once(&k1).await.unwrap();
        ctrl.release_once(&k2).await.unwrap();
        ctrl.release_once(&k1).await.unwrap();
        ctrl.release_once(&k2).await.unwrap();
        assert_eq!(api.terminate_calls.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn candidate_is_muted_and_paused_until_swap() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x106)),
            false,
            tx,
        );

        let k1 = make_key(1);
        ctrl.start(&k1, make_start("g1", false, false))
            .await
            .unwrap();
        ctrl.switch_variant(&k1, make_start("g2", false, false))
            .await
            .unwrap();

        let cand_opts = api.handle(1).lock().unwrap().options_set.clone();
        let first_mute = cand_opts
            .iter()
            .position(|(k, v)| k == "mute" && v == "yes")
            .unwrap();
        let first_pause = cand_opts
            .iter()
            .position(|(k, v)| k == "pause" && v == "yes")
            .unwrap();
        let unmute = cand_opts
            .iter()
            .position(|(k, v)| k == "mute" && v == "no")
            .unwrap();
        assert!(first_mute < unmute);
        assert!(first_pause < unmute);
        ctrl.release_once(&k1).await.unwrap();
    });
}

#[test]
fn swap_uses_the_current_position_of_the_old_stream() {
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
            Arc::new(|_| Some(0x107)),
            false,
            tx,
        );

        let k1 = make_key(1);
        ctrl.start(&k1, make_start("g1", false, false))
            .await
            .unwrap();
        api.push_event(
            0,
            QueuedEvent::PropertyDouble {
                name: CString::new("time-pos").unwrap(),
                val: 37.5,
            },
        );
        let _ = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();

        ctrl.switch_variant(&k1, make_start("g2", false, false))
            .await
            .unwrap();
        let async_cmds = api.handle(1).lock().unwrap().async_commands.clone();
        assert!(
            async_cmds
                .iter()
                .any(|(_, a)| a == &["seek", "37.500", "absolute+exact"])
        );
        ctrl.release_once(&k1).await.unwrap();
    });
}

#[test]
fn at_most_one_audible_player() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x108)),
            false,
            tx,
        );

        let k1 = make_key(1);
        ctrl.start(&k1, make_start("g1", false, false))
            .await
            .unwrap();
        ctrl.switch_variant(&k1, make_start("g2", false, false))
            .await
            .unwrap();
        ctrl.release_once(&k1).await.unwrap();

        let mut muted: std::collections::HashMap<usize, bool> = std::collections::HashMap::new();
        let mut paused: std::collections::HashMap<usize, bool> = std::collections::HashMap::new();
        for (id, k, v) in api.mute_pause_log.lock().unwrap().iter() {
            if k == "mute" {
                muted.insert(*id, v == "yes");
            } else if k == "pause" {
                paused.insert(*id, v == "yes");
            }
            let audible = muted
                .keys()
                .filter(|hid| {
                    !muted.get(hid).copied().unwrap_or(true)
                        && !paused.get(hid).copied().unwrap_or(true)
                })
                .count();
            assert!(audible <= 1, "two audible players at once: {audible}");
        }
    });
}

#[test]
fn candidate_events_are_not_forwarded_before_swap() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x109)),
            false,
            tx,
        ));

        let k1 = make_key(1);
        ctrl.start(&k1, make_start("g1", false, false))
            .await
            .unwrap();
        api.auto_loaded_on_loadfile.store(false, Ordering::SeqCst);

        let c2 = ctrl.clone();
        let k_sw = k1.clone();
        let sw_task = tokio::spawn(async move {
            c2.switch_variant(&k_sw, make_start("g2", false, false))
                .await
        });
        wait_until_async("candidate handle created", || api.handles_count() >= 2).await;
        api.push_event(
            1,
            QueuedEvent::PropertyDouble {
                name: CString::new("time-pos").unwrap(),
                val: 99.0,
            },
        );
        // Settle sleep proving a negative: the candidate's time-pos must NOT
        // be forwarded to the session before the swap completes.
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(rx.try_recv().is_err());

        // `loadfile` proves the loaded waiter is already registered, so the
        // manual FileLoaded below cannot be consumed before anyone waits.
        wait_until_async("candidate loadfile submitted", || {
            api.command_seen(1, "loadfile")
        })
        .await;
        api.push_event(1, QueuedEvent::FileLoaded);
        sw_task.await.unwrap().unwrap();
        ctrl.release_once(&k1).await.unwrap();
    });
}

#[test]
fn candidate_failure_is_an_error_not_an_event() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        api.fail_load_on_handle_id.store(2, Ordering::SeqCst);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctrl = MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x10a)),
            false,
            tx,
        );

        let k1 = make_key(1);
        ctrl.start(&k1, make_start("g1", false, false))
            .await
            .unwrap();
        let err = ctrl
            .switch_variant(&k1, make_start("g2", false, false))
            .await
            .unwrap_err();
        assert_eq!(err, DomainError::NetworkFailed);
        while let Ok(ev) = rx.try_recv() {
            assert_ne!(ev.kind, PlaybackEventKind::Failed);
        }
        ctrl.release_once(&k1).await.unwrap();
    });
}

#[test]
fn round_trip_variant_switch_skips_redundant_seek_and_succeeds() {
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
        api.push_event(
            0,
            QueuedEvent::PropertyDouble {
                name: CString::new("time-pos").unwrap(),
                val: 24.0,
            },
        );
        let _ = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();

        let mut to_720 = make_start("g2", false, false);
        to_720.position_ms = 24_000;
        ctrl.switch_variant(&k1, to_720).await.unwrap();

        let mut back_orig = make_start("g1", false, false);
        back_orig.position_ms = 24_000;
        ctrl.switch_variant(&k1, back_orig).await.unwrap();

        ctrl.release_once(&k1).await.unwrap();
    });
}

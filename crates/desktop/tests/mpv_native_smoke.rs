#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#![cfg(windows)]

#[path = "mpv_native_smoke/stubs.rs"]
mod stubs;
#[path = "mpv_native_smoke/win.rs"]
mod win;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mypikpak_core::capability::{AdapterKind, CapabilityService};
use mypikpak_core::playback::{
    HistoryService, MediaSessionController, PlaybackService, SubtitleSource,
};
use mypikpak_core::session::SessionService;
use mypikpak_desktop::platform::credentials::FakeCredentialStore;
use mypikpak_desktop::platform::mpv::player::{Player, fixed_options};
use mypikpak_desktop::platform::mpv::{MpvController, MpvLib, REGISTERED_DLL_SHA256};
use mypikpak_desktop::wiring::run_event_pump;
use mypikpak_domain::playback::{
    EntryId, PlaybackAction, PlaybackEventKind, PlaybackPhase, PlaybackRate, SubtitleFormat,
    TrackKind,
};
use mypikpak_provider_fake::auth::{Account, FakeAuth};
use stubs::{RealClock, SmokeFilms, SmokeHost, SmokeOpener, SmokeRemote, SmokeResolver};
use tokio::sync::mpsc;
use win::{CountingApi, OffscreenGuard, OffscreenWindow, process_handle_and_thread_counts};

#[test]
#[ignore = "manual: needs the real libmpv DLL and sample media"]
fn real_dll_end_to_end_smoke() {
    let dll = std::env::var("MYPIKPAK_SMOKE_DLL").expect("set MYPIKPAK_SMOKE_DLL to libmpv-2.dll");
    let samples = PathBuf::from(
        std::env::var("MYPIKPAK_SMOKE_SAMPLES").expect("set MYPIKPAK_SMOKE_SAMPLES to samples dir"),
    );
    assert!(
        samples.join("h264_1080p60.mp4").exists(),
        "missing sample mp4 in {}",
        samples.display()
    );
    let lib = MpvLib::load(Path::new(&dll), REGISTERED_DLL_SHA256).expect("load verified libmpv");
    let term_calls = Arc::new(AtomicUsize::new(0));
    let api = Arc::new(CountingApi {
        inner: lib.clone(),
        terminate_calls: term_calls.clone(),
    });

    let _guard = OffscreenGuard::start();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let corrupt = dir.path().join("corrupt.mp4");
        std::fs::write(
            &corrupt,
            b"not-a-valid-mp4-random-corrupt-bytes-0123456789abcdef",
        )
        .unwrap();

        let win = OffscreenWindow::create(320, 180);
        // Check audio-stream-silence + ao-reload return codes directly on a live Player (NAT-23).
        {
            let mut opts = fixed_options(true);
            opts.push(("ao", "null"));
            let p = Player::new(lib, &opts, win.wid(), Arc::new(|_| {})).expect("player init");
            p.set_property_string("audio-stream-silence", "no")
                .expect("silence=no");
            p.command(&["ao-reload"])
                .expect("ao-reload after silence=no");
            p.set_property_string("audio-stream-silence", "yes")
                .expect("silence=yes");
            p.command(&["ao-reload"])
                .expect("ao-reload after silence=yes");
            let _ = p.close();
        }

        let catalog = include_str!("../../../specs/providers/pikpak/catalog.json");
        let caps = Arc::new(
            CapabilityService::new(
                catalog,
                &[
                    ("auth.session.login", AdapterKind::Fake),
                    ("media.stream.resolve", AdapterKind::Fake),
                ],
            )
            .unwrap(),
        );
        let session = Arc::new(SessionService::new(
            "smoke".into(),
            caps.clone(),
            Some(Arc::new(FakeAuth::default())),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        ));
        let sid = session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;

        let wid_val = Arc::new(Mutex::new(None::<u64>));
        let wid_ref = wid_val.clone();
        let (tx, rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(MpvController::new_for_smoke_test(
            api,
            Arc::new(SmokeResolver),
            Arc::new(move |_| *wid_ref.lock().unwrap()),
            true,
            true,
            tx,
        ));
        let clock = Arc::new(RealClock);
        let history = Arc::new(HistoryService::new(
            clock,
            Arc::new(|| Some("tok".into())),
            session.clone(),
        ));
        let svc = Arc::new(PlaybackService::new(
            caps,
            session,
            Arc::new(SmokeRemote {
                samples: samples.clone(),
                missing: dir.path().join("missing.mp4"),
                corrupt,
            }),
            Arc::new(SmokeFilms),
            ctrl.clone(),
            history,
            Arc::new(SmokeOpener),
            Arc::new(SmokeHost),
        ));
        tokio::spawn(run_event_pump(svc.clone(), rx));

        // 1. Open (pending -> attach_window) + play 3s
        let op = svc
            .open(&sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        let mut sub = svc.subscribe_events(&op.key, &sid).await.unwrap();
        *wid_val.lock().unwrap() = Some(win.wid());
        ctrl.attach_window("viewer-1", win.wid()).await.unwrap();

        let mut ticks = Vec::new();
        let mut duration_ms = 0u64;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            win.pump_messages();
            while let Ok(ev) = sub.try_recv() {
                if ev.kind == PlaybackEventKind::PositionTick
                    && let Some(p) = ev.position_ms
                {
                    ticks.push(p);
                }
                if let Some(st) = ev.state
                    && st.duration_ms > 0
                {
                    duration_ms = st.duration_ms;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            ticks.len() >= 2 && ticks.last() > ticks.first(),
            "ticks did not increase: {ticks:?}"
        );
        assert!(duration_ms > 0, "duration not reported");

        // 2. Pause / exact seek (within 100 ms while paused) / resume / rate / volume
        svc.control(&op.key, &sid, PlaybackAction::Pause)
            .await
            .unwrap();
        svc.seek(&op.key, &sid, 5000).await.unwrap();
        let mut seek_pos = None;
        let s_end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < s_end {
            win.pump_messages();
            while let Ok(ev) = sub.try_recv() {
                if let Some(p) = ev.position_ms
                    && (4900..=5100).contains(&p)
                {
                    seek_pos = Some(p);
                }
            }
            if seek_pos.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        assert!(seek_pos.is_some(), "exact seek position check failed");
        svc.control(&op.key, &sid, PlaybackAction::Play)
            .await
            .unwrap();
        svc.set_rate(&op.key, &sid, PlaybackRate::R1_5)
            .await
            .unwrap();
        svc.set_volume(&op.key, &sid, 50, false).await.unwrap();

        // 3. Step to mkv -> old handle released once, no old-key events, tracks + local sub.srt track
        while sub.try_recv().is_ok() {}
        let term_before_step = term_calls.load(Ordering::SeqCst);
        let step_res = svc
            .control(&op.key, &sid, PlaybackAction::StepNext)
            .await
            .unwrap();
        // The old player is closed in the background, so that a slow native
        // destroy cannot hold up the switch (mpv_native/retirement.rs).
        let release_end = Instant::now() + Duration::from_secs(5);
        while term_calls.load(Ordering::SeqCst) == term_before_step && Instant::now() < release_end
        {
            win.pump_messages();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            term_calls.load(Ordering::SeqCst),
            term_before_step + 1,
            "step must release old handle once"
        );
        let mut tracks = Vec::new();
        let mut e2_dur = 0u64;
        // Drain any old-key events already queued in `sub` before `StepNext` returned,
        // while keeping `step_res.key` snapshots.
        while let Ok(ev) = sub.try_recv() {
            if ev.session == step_res.key {
                if let Some(st) = &ev.state
                    && st.duration_ms > 0
                {
                    e2_dur = st.duration_ms;
                }
                if let Some(tr) = ev.tracks
                    && !tr.is_empty()
                {
                    tracks = tr;
                }
            }
        }
        let t_end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < t_end {
            win.pump_messages();
            while let Ok(ev) = sub.try_recv() {
                assert_ne!(ev.session, op.key, "old-key event arrived after step");
                if let Some(st) = &ev.state
                    && st.duration_ms > 0
                {
                    e2_dur = st.duration_ms;
                }
                if let Some(tr) = ev.tracks
                    && !tr.is_empty()
                {
                    tracks = tr;
                }
            }
            if !tracks.is_empty() && e2_dur > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        assert!(!tracks.is_empty(), "mkv tracks did not arrive");
        if let Some(a) = tracks.iter().find(|t| t.kind == TrackKind::Audio) {
            svc.select_track(
                &step_res.key,
                &sid,
                TrackKind::Audio,
                Some(a.track_id.clone()),
            )
            .await
            .unwrap();
        }
        if let Some(s) = tracks.iter().find(|t| t.kind == TrackKind::Subtitle) {
            svc.select_track(
                &step_res.key,
                &sid,
                TrackKind::Subtitle,
                Some(s.track_id.clone()),
            )
            .await
            .unwrap();
        }
        let srt = std::fs::read_to_string(samples.join("sub.srt")).unwrap();
        ctrl.load_subtitle(
            &step_res.key,
            SubtitleSource {
                grant_id: "sub-1".into(),
                file_name: "sub.srt".into(),
                format: SubtitleFormat::Srt,
                text: srt,
            },
        )
        .await
        .unwrap();
        let mut saw_local_sub = false;
        let ls_end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < ls_end {
            win.pump_messages();
            while let Ok(ev) = sub.try_recv() {
                assert_ne!(ev.session, op.key, "old-key event arrived");
                if let Some(tr) = ev.tracks
                    && tr
                        .iter()
                        .any(|t| t.kind == TrackKind::Subtitle && !t.embedded)
                {
                    saw_local_sub = true;
                }
            }
            if saw_local_sub {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        assert!(saw_local_sub, "local subtitle did not appear as a track");

        // 4. Variant switch (valid + missing fallback + corrupt fallback; old stream advances, no Failed)
        let sw_ok = svc
            .switch_variant(&step_res.key, &sid, "second")
            .await
            .unwrap();
        assert!(!sw_ok.fell_back && sw_ok.to_variant_id == "second");
        for bad in ["missing", "corrupt"] {
            let sw_fb = svc.switch_variant(&step_res.key, &sid, bad).await.unwrap();
            assert!(sw_fb.fell_back && sw_fb.to_variant_id == "second");
        }
        let mut adv_ticks = Vec::new();
        let adv_end = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < adv_end {
            win.pump_messages();
            while let Ok(ev) = sub.try_recv() {
                assert_ne!(
                    ev.kind,
                    PlaybackEventKind::Failed,
                    "fallback emitted Failed"
                );
                if ev.session == step_res.key
                    && ev.kind == PlaybackEventKind::PositionTick
                    && let Some(p) = ev.position_ms
                {
                    adv_ticks.push(p);
                }
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        assert!(
            adv_ticks.len() >= 2 && adv_ticks.last() > adv_ticks.first(),
            "old stream did not advance after fallback: {adv_ticks:?}"
        );

        // 5. Ended + close
        svc.seek(
            &step_res.key,
            &sid,
            e2_dur.max(duration_ms).saturating_sub(250),
        )
        .await
        .unwrap();
        let mut saw_ended = false;
        let e_end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < e_end {
            win.pump_messages();
            while let Ok(ev) = sub.try_recv() {
                if ev.session == step_res.key
                    && ev
                        .state
                        .as_ref()
                        .is_some_and(|s| s.phase == PlaybackPhase::Ended)
                {
                    saw_ended = true;
                }
            }
            if saw_ended {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        assert!(saw_ended, "expected PlaybackPhase::Ended");
        svc.close(&step_res.key, &sid).await.unwrap();

        // 6. 10 rounds open/close: >=5 via pending+attach, wait for a real tick each round
        let mut baseline = None;
        let mut last = (0, 0);
        for round in 0..10 {
            let use_pending = round % 2 == 0;
            *wid_val.lock().unwrap() = if use_pending { None } else { Some(win.wid()) };
            let r = svc
                .open(&sid, "viewer-1", EntryId("e1".into()))
                .await
                .unwrap();
            let mut rsub = svc.subscribe_events(&r.key, &sid).await.unwrap();
            if use_pending {
                *wid_val.lock().unwrap() = Some(win.wid());
                ctrl.attach_window("viewer-1", win.wid()).await.unwrap();
            }
            let mut got_tick = false;
            let t0 = Instant::now() + Duration::from_secs(3);
            while Instant::now() < t0 {
                win.pump_messages();
                while let Ok(ev) = rsub.try_recv() {
                    if ev.session == r.key && ev.kind == PlaybackEventKind::PositionTick {
                        got_tick = true;
                    }
                }
                if got_tick {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
            assert!(got_tick, "round {round} did not receive a PositionTick");
            svc.close(&r.key, &sid).await.unwrap();
            last = process_handle_and_thread_counts();
            if round == 2 {
                baseline = Some(last);
            }
        }
        let base = baseline.unwrap();
        println!("SMOKE handles/threads base={base:?} after_10={last:?}");
        assert!(
            last.0 <= base.0 + 16 && last.1 <= base.1 + 4,
            "resource growth: base={base:?} last={last:?}"
        );
        assert_eq!(ctrl.session_count(), 0);
    });
}

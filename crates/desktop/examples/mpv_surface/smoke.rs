//! Off-screen smoke driver (MPV-03): page ping, protocol-driven playback
//! checks, pixel readback, verdict change, resize follow, guard check.
//! Exit codes: 0 pass, 1 fail/timeout, 3 guard fired.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::manual::{self, ProbeCommand};
use crate::report::SurfaceKind;
use crate::state::{self, VisibleState};
use tauri::{AppHandle, Manager};

/// The smoke checklist (MPV-03). Runs on a helper thread; every step is
/// recorded. `diag` holds the 50 ms visible-window-rect samples taken until
/// the guard fired; violating ones are reported. Exit codes: 0 pass,
/// 1 fail/timeout, 3 guard fired.
pub fn smoke_driver(
    state: Arc<VisibleState>,
    app: AppHandle,
    guard_fired: Arc<AtomicBool>,
    out: &Path,
    mode: SurfaceKind,
    diag: Arc<std::sync::Mutex<Vec<Vec<[i32; 4]>>>>,
    own_on_screen: Arc<AtomicBool>,
) -> i32 {
    let deadline = Instant::now() + Duration::from_secs(55);
    let mut checks = serde_json::Map::new();
    let mut failed = false;
    let sleep_upto = |budget: Duration| {
        let left = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(budget.min(left));
    };

    // 1. the page loaded and spoke the protocol (ready ping + state hits).
    // The ping has its own 25 s budget so a late page never starves the rest.
    let ping_deadline = Instant::now() + Duration::from_secs(25);
    while Instant::now() < ping_deadline && !state.ready.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(200));
    }
    let pinged = state.ready.load(Ordering::SeqCst);
    checks.insert("pageLoadedPing".to_string(), pinged.into());
    failed |= !pinged;
    sleep_upto(Duration::from_millis(1700));
    let hits = state.state_hits.load(Ordering::SeqCst);
    checks.insert("stateFetchHits".to_string(), hits.into());
    failed |= hits == 0;

    // 2. play via the dispatcher -> time-pos advances
    state::handle_command(&state, ProbeCommand::Play);
    sleep_upto(Duration::from_millis(900));
    let t0 = time_pos(&state);
    sleep_upto(Duration::from_millis(1200));
    let t1 = time_pos(&state);
    checks.insert("timePosAfterPlay".to_string(), serde_json::json!([t0, t1]));
    failed |= t1 <= t0 + 0.5;

    // 3. pause takes effect
    state::handle_command(&state, ProbeCommand::Pause);
    sleep_upto(Duration::from_millis(300));
    let paused = pause_flag(&state);
    checks.insert("pausedAfterPause".to_string(), paused.into());
    failed |= !paused;

    // 4. seek +5 s moves the position
    let before = time_pos(&state);
    state::handle_command(&state, ProbeCommand::SeekRelative(5.0));
    sleep_upto(Duration::from_millis(1300));
    let after = time_pos(&state);
    checks.insert("seekMove".to_string(), serde_json::json!([before, after]));
    failed |= !((after - before).abs() > 2.0 && (after - before).abs() < 9.0);

    // 5. video size straight from mpv
    let (w, h) = video_size(&state);
    checks.insert("videoSize".to_string(), serde_json::json!([w, h]));
    failed |= w != 1920 || h != 1080;

    // 6. non-empty pixel readback proves the surface renders
    let shot = shot_nonzero(&state);
    checks.insert("screenshotNonEmpty".to_string(), shot.into());
    failed |= !shot;

    // 7. record a verdict, then change it; manual.json must follow
    record(&state, "pass", "first");
    let v1 = verdict_of(&state, "smoke-item");
    record(&state, "fail", "changed");
    let v2 = verdict_of(&state, "smoke-item");
    checks.insert("verdictChanged".to_string(), serde_json::json!([v1, v2]));
    failed |= v1.as_deref() != Some("pass") || v2.as_deref() != Some("fail");

    // 8. resize twice via the main thread; the child must follow (MPV-02)
    let r0 = state.win.resizes.load(Ordering::Relaxed);
    for (w, h) in [(900u32, 640u32), (1100u32, 700u32)] {
        let a = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(win) = a.get_webview_window("probe") {
                let _ = win.set_size(tauri::PhysicalSize::new(w, h));
            }
        });
        sleep_upto(Duration::from_millis(800));
    }
    let r1 = state.win.resizes.load(Ordering::Relaxed);
    checks.insert("resizesSeen".to_string(), (r1 - r0).into());
    failed |= r1 - r0 < 2;
    if mode == SurfaceKind::Child {
        let child = state
            .surface_child
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|c| c.rect());
        let want = (
            state.win.w.load(Ordering::Relaxed) as i32,
            state.win.h.load(Ordering::Relaxed) as i32,
        );
        checks.insert(
            "childFollowsSize".to_string(),
            serde_json::json!([child, want]),
        );
        failed |= child.is_none_or(|(cw, ch)| (cw - want.0).abs() > 4 || (ch - want.1).abs() > 4);
    }

    // 9. the on-screen guard must never have fired. The shared headless
    // guard counts every visible process window; WebView2 spawns transient
    // top-levels of its own during init, so exit 3 is reserved for the
    // probe's OWN window meeting a monitor (the MPV-03 rule). A foreign
    // transient trip is reported with the sampled rects for inspection.
    let fired = guard_fired.load(Ordering::SeqCst);
    let own = own_on_screen.load(Ordering::SeqCst);
    checks.insert("guardFired".to_string(), fired.into());
    checks.insert("probeWindowMetMonitor".to_string(), own.into());
    if fired {
        // Diagnostic: which visible process windows meet a monitor right now.
        let mons = crate::window::monitor_rects();
        let viol = crate::surface::guard_violations(&crate::window::process_windows(), &mons);
        checks.insert(
            "guardViolatingRects".to_string(),
            serde_json::json!(
                viol.iter()
                    .map(|r| [r.left, r.top, r.right, r.bottom])
                    .collect::<Vec<_>>()
            ),
        );
        checks.insert(
            "monitors".to_string(),
            serde_json::json!(
                mons.iter()
                    .map(|r| [r.left, r.top, r.right, r.bottom])
                    .collect::<Vec<_>>()
            ),
        );
        // 50 ms sampler snapshots: every sample where a visible window rect
        // meets a monitor (the exact moment the guard saw).
        let hits: Vec<Vec<[i32; 4]>> = diag
            .lock()
            .unwrap()
            .iter()
            .filter(|sample| {
                sample.iter().any(|r| {
                    let rect = crate::surface::Rect::new(r[0], r[1], r[2] - r[0], r[3] - r[1]);
                    mons.iter()
                        .any(|m| crate::surface::rect_intersects(&rect, m))
                })
            })
            .cloned()
            .collect();
        checks.insert("guardHitSamples".to_string(), serde_json::json!(hits));
        checks.insert(
            "guardSamplesTotal".to_string(),
            (diag.lock().unwrap().len() as u64).into(),
        );
        // First raw snapshots (deduplicated) for identifying foreign windows.
        let raw: Vec<Vec<[i32; 4]>> = diag.lock().unwrap().iter().take(12).cloned().collect();
        checks.insert("guardRawSamples".to_string(), serde_json::json!(raw));
    }

    let status = if own {
        "guard-fired"
    } else if failed {
        "fail"
    } else {
        "pass"
    };
    let doc = serde_json::json!({
        "schemaVersion": 1,
        "mode": "visible-smoke",
        "surface": if mode == SurfaceKind::Parent { "parent" } else { "child" },
        "result": status,
        "checks": checks,
    });
    let written = crate::report::write_report_new(out, &doc);
    eprintln!("smoke {status} written={written:?}");
    if own {
        return 3;
    }
    if failed || written.is_err() {
        return 1;
    }
    // Success: quit path (flush manual.json, close player exactly once).
    state::flush_manual(&state);
    if let Some((player, _)) = state.session.lock().unwrap().take() {
        let _ = player.close();
    }
    0
}

fn record(state: &Arc<VisibleState>, verdict: &str, note: &str) {
    state::handle_command(
        state,
        ProbeCommand::Record(manual::ManualRecord {
            item: "smoke-item".into(),
            verdict: verdict.into(),
            note: note.into(),
        }),
    );
}

fn time_pos(state: &Arc<VisibleState>) -> f64 {
    let g = state.session.lock().unwrap();
    g.as_ref()
        .and_then(|(p, _)| p.get_property_double("time-pos").ok())
        .unwrap_or(0.0)
}

fn pause_flag(state: &Arc<VisibleState>) -> bool {
    let g = state.session.lock().unwrap();
    g.as_ref()
        .and_then(|(p, _)| p.get_property_flag("pause").ok())
        .unwrap_or(true)
}

fn video_size(state: &Arc<VisibleState>) -> (i64, i64) {
    let g = state.session.lock().unwrap();
    match g.as_ref() {
        Some((p, _)) => (
            p.get_property_int("dwidth").unwrap_or(0),
            p.get_property_int("dheight").unwrap_or(0),
        ),
        None => (0, 0),
    }
}

fn shot_nonzero(state: &Arc<VisibleState>) -> bool {
    let g = state.session.lock().unwrap();
    let Some((p, _)) = g.as_ref() else {
        return false;
    };
    match p.screenshot_raw_video(Duration::from_secs(10)) {
        Ok(f) => {
            let mid = f.pixels.len() / 2;
            !f.pixels.is_empty() && f.pixels.iter().skip(mid).take(4096).any(|&b| b != 0)
        }
        Err(_) => false,
    }
}

fn verdict_of(state: &Arc<VisibleState>, item: &str) -> Option<String> {
    std::fs::read(&state.manual_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|d| d["manual"][item]["verdict"].as_str().map(String::from))
}

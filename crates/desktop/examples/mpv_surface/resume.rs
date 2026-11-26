//! Resume-probe sub-mode: quantify the "pause for a while, then continue"
//! stutter off-screen. Baseline rows: three files x pause {5, 30} s x 3
//! repeats + one 120 s pause each; matrix rows: h264_1080p60, pause 30 s,
//! three repeats per option set. Data only: measured values, or null with
//! a reason (M8-R53); no conclusions land in the JSON.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::barcode;
use crate::events::{Inbox, PlayerEvent};
use crate::ffi::{MpvLib, ProbeError, ProbeResult};
use crate::player::Player;
use crate::report::{
    ParsedArgs, chrono_like_stamp, measured_or_null, run_id as new_run_id, write_report_new,
};
use crate::resume_env::{self, PlanStep};
use crate::sample::COUNTERS;
use crate::surface::Guard;
use crate::window::{OffscreenSurface, SurfaceMode};

pub const PLAY_SECONDS: f64 = 5.0;
pub const OBSERVE_CAP_MS: f64 = 15_000.0;
pub const SHOT_PERIOD_MS: f64 = 150.0;
pub const TP_PERIOD_MS: f64 = 250.0;
pub const TICK: Duration = Duration::from_millis(50);
pub const COUNTERS_WINDOW_MS: f64 = 2000.0;
pub const PHASE_BUDGET: Duration = Duration::from_secs(9 * 60);

type Reasons = BTreeMap<String, String>;

fn key(step: &PlanStep) -> String {
    format!("{}|{}|{}", step.file, step.pause_secs, step.combo)
}

/// Runs one phase of the resume probe; returns guard_fired. The JSON is
/// always written (partial data on abort) unless the file already exists.
pub fn run(args: &ParsedArgs) -> ProbeResult<bool> {
    let lib = MpvLib::load(&args.libmpv, crate::ffi::REGISTERED_DLL_SHA256)?;
    let phase = args
        .resume_phase
        .clone()
        .unwrap_or_else(|| "all".to_string());
    let steps = resume_env::phase_plan(&phase);
    let out = args
        .probe_json
        .clone()
        .ok_or_else(|| ProbeError::Usage("--probe-json is required for --resume-probe".into()))?;
    let guard = Guard::start();
    let started_at = chrono_like_stamp();
    let deadline = Instant::now() + PHASE_BUDGET;
    let mut reasons: Reasons = BTreeMap::new();
    let mut errors: Vec<String> = Vec::new();
    let mut rows: Vec<serde_json::Value> = Vec::new();
    let mut seen: HashMap<String, u32> = HashMap::new();
    let combos = resume_env::combos();
    let mut aborted: Option<String> = None;
    for step in &steps {
        let fired = guard.fired.load(Ordering::SeqCst);
        if fired || Instant::now() >= deadline {
            aborted = Some(if fired {
                "window guard fired".to_string()
            } else {
                "phase budget exhausted".to_string()
            });
            break;
        }
        let idx = seen.entry(key(step)).or_insert(0);
        *idx += 1;
        let combo = combos.iter().find(|c| c.label == step.combo);
        let Some(combo) = combo else {
            reasons.insert(format!("row.{}.combo", key(step)), "unknown combo".into());
            continue;
        };
        let row = one_step(
            &lib,
            &args.samples,
            step,
            *idx,
            combo.audible_ao,
            combo.overrides,
            &guard,
            deadline,
            &mut reasons,
            &mut errors,
        );
        rows.push(row);
    }
    let fired = guard.fired.load(Ordering::SeqCst);
    let exe_sha = std::env::current_exe()
        .ok()
        .and_then(|p| crate::digest::sha256_hex_of_file(&p).ok());
    let mut exe_reason = Reasons::new();
    let exe_value = measured_or_null(
        exe_sha.map(|s| serde_json::json!(s)),
        "exeSha256",
        &mut exe_reason,
    );
    for (k, v) in exe_reason {
        reasons.insert(format!("environment.{k}"), v);
    }
    let power = resume_env::power_json(&mut reasons);
    let gpu = resume_env::gpu_json(&mut reasons);
    let doc = serde_json::json!({
        "schemaVersion": 1,
        "mode": "resume-probe",
        "runId": new_run_id(),
        "phase": phase,
        "startedAt": started_at,
        "finishedAt": chrono_like_stamp(),
        "environment": {
            "osBuild": crate::metrics::os_build(),
            "cpu": { "model": crate::metrics::cpu_model(), "cores": crate::metrics::cpu_count() },
            "dllSha256": lib.sha256,
            "exeSha256": exe_value,
            "power": power,
            "gpu": gpu,
            "windowMode": "offscreen-popup (same as the official headless runs)",
        },
        "gate": {
            "windowGuard": {
                "fired": fired,
                "intervalMs": 100,
                "phaseBudgetSeconds": PHASE_BUDGET.as_secs(),
                "abortedEarly": aborted.clone(),
            },
            "gpuPowerHint": {
                "value": null,
                "reason": "the D3D11 GPU power hint is not exposed through the mpv client \
                           API and system power settings must not be changed (hard rule)",
            },
        },
        "plan": steps.iter().map(|s| serde_json::json!({
            "file": s.file, "pauseSeconds": s.pause_secs, "combo": s.combo,
        })).collect::<Vec<_>>(),
        "rows": rows,
        "unmeasuredReasons": reasons,
        "errors": errors,
    });
    write_report_new(&out, &doc)?;
    Ok(fired)
}

#[allow(clippy::too_many_arguments)]
fn one_step(
    lib: &std::sync::Arc<MpvLib>,
    samples_dir: &Path,
    step: &PlanStep,
    repeat: u32,
    audible_ao: bool,
    overrides: &[(&'static str, &'static str)],
    guard: &Guard,
    deadline: Instant,
    reasons: &mut Reasons,
    errors: &mut Vec<String>,
) -> serde_json::Value {
    let tag = format!("{}.r{repeat}", key(step));
    let mut notes: Vec<String> = Vec::new();
    let options = resume_env::apply_overrides(overrides);
    let file = samples_dir.join(step.file);
    if !file.exists() {
        reasons.insert(
            format!("{tag}.file"),
            format!("missing sample {}", file.display()),
        );
        return row_shell(step, repeat, &options, serde_json::json!(null));
    }
    let surface = match OffscreenSurface::create(SurfaceMode::Offscreen, 1920, 1080) {
        Ok(s) => s,
        Err(e) => {
            reasons.insert(format!("{tag}.surface"), e);
            return row_shell(step, repeat, &options, serde_json::json!(null));
        }
    };
    let (player, mut inbox) = match Player::new(lib.clone(), &options, surface.wid()) {
        Ok(pair) => pair,
        Err(e) => {
            reasons.insert(format!("{tag}.player"), e.to_string());
            return row_shell(step, repeat, &options, serde_json::json!(null));
        }
    };
    let _ = player.observe_property("pause", crate::ffi::MPV_FORMAT_FLAG);
    let loaded = player
        .command(&["loadfile", &file.to_string_lossy()])
        .and_then(|()| {
            inbox.wait_for(
                |ev| matches!(ev, PlayerEvent::FileLoaded),
                (Instant::now() + Duration::from_secs(20)).min(deadline),
            )
        });
    if let Err(e) = loaded {
        notes.push(format!("loadfile: {e}"));
        let _ = player.close();
        return row_shell(step, repeat, &options, serde_json::json!(notes));
    }
    let muted = mute_check(&player, audible_ao, reasons, &tag);
    let play_res = player.set_property_string("pause", "no");
    if let Err(e) = &play_res {
        notes.push(format!("play: {e}"));
    }
    nap(
        Duration::from_secs_f64(PLAY_SECONDS),
        deadline,
        &mut inbox,
        errors,
    );
    let pause_res = player.set_property_string("pause", "yes");
    if let Err(e) = &pause_res {
        notes.push(format!("pause: {e}"));
    }
    nap(Duration::from_millis(250), deadline, &mut inbox, errors);
    let paused = player.get_property_flag("pause").ok();
    nap(
        Duration::from_secs(step.pause_secs),
        deadline,
        &mut inbox,
        errors,
    );
    // Baselines at the resume boundary.
    let counters_start = counters_snapshot(&player);
    let efn_pre = player.get_property_double("estimated-frame-number").ok();
    if efn_pre.is_none() {
        reasons.insert(
            format!("{tag}.estimated-frame-number"),
            "property read failed (unavailable in this mpv build)".into(),
        );
    }
    let tp_pre = player.get_property_double("time-pos").ok();
    let (pre_lumas, square, shot_pre_err) = pre_shot(&player);
    let pre_shot_ok = shot_pre_err.is_none();
    if let Some(e) = &shot_pre_err {
        reasons.insert(format!("{tag}.pre-resume-screenshot"), e.clone());
    }
    // Resume and observe.
    let t0 = Instant::now();
    let resume_err = player
        .set_property_string("pause", "no")
        .err()
        .map(|e| e.to_string());
    let mut first_efn_ms: Option<f64> = None;
    let mut first_pixel_ms: Option<f64> = None;
    let mut real_speed_ms: Option<f64> = None;
    let mut tp_samples: Vec<(f64, f64)> = Vec::new();
    let mut last_tp_at = -1e9;
    let mut last_lumas = pre_lumas;
    let mut counters_end: Option<Counters> = None;
    let (mut efn_polls, mut shot_polls, mut shot_failures, mut decode_failures) =
        (0u32, 0u32, 0u32, 0u32);
    let mut next_shot = 0.0f64;
    loop {
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        if ms > OBSERVE_CAP_MS
            || first_efn_ms.is_some()
                && first_pixel_ms.is_some()
                && real_speed_ms.is_some()
                && counters_end.is_some()
        {
            break;
        }
        if guard.fired.load(Ordering::SeqCst) || Instant::now() >= deadline {
            break;
        }
        if first_efn_ms.is_none() {
            efn_polls += 1;
            let now_efn = player.get_property_double("estimated-frame-number").ok();
            if let Some(pre) = efn_pre
                && let Some(v) = now_efn
                && v > pre
            {
                first_efn_ms = Some(ms);
            }
        }
        if ms - last_tp_at >= TP_PERIOD_MS
            && let Ok(tp) = player.get_property_double("time-pos")
        {
            tp_samples.push((ms, tp));
            last_tp_at = ms;
        }
        if real_speed_ms.is_none() {
            real_speed_ms = resume_env::real_speed_start_ms(&tp_samples);
        }
        if ms >= next_shot && first_pixel_ms.is_none() && square != 0 {
            next_shot = ms + SHOT_PERIOD_MS;
            shot_polls += 1;
            match player.screenshot_raw_video(Duration::from_secs(5)) {
                Ok(f) => match barcode::cell_lumas(&f, square) {
                    Some(l) => {
                        if let Some(prev) = &last_lumas
                            && l != *prev
                        {
                            first_pixel_ms = Some(ms);
                        }
                        last_lumas = Some(l);
                    }
                    None => decode_failures += 1,
                },
                Err(_) => shot_failures += 1,
            }
        }
        if counters_end.is_none() && ms >= COUNTERS_WINDOW_MS {
            counters_end = Some(counters_snapshot(&player));
        }
        std::thread::sleep(TICK.min(budget(deadline)));
        for ev in inbox.try_drain() {
            if let PlayerEvent::Log(level, text) = &ev
                && (level == "error" || level == "warn")
            {
                errors.push(format!("{tag} mpv {level}: {}", text.trim()));
            }
        }
    }
    if counters_end.is_none() {
        counters_end = Some(counters_snapshot(&player));
    }
    let end_map = counters_end.expect("set just above");
    if first_efn_ms.is_none() {
        reasons.insert(
            format!("{tag}.resumeToFirstEfnChangeMs"),
            format!("no change within {OBSERVE_CAP_MS:.0} ms cap"),
        );
    }
    if first_pixel_ms.is_none() {
        reasons.insert(
            format!("{tag}.resumeToFirstPixelChangeMs"),
            if square == 0 {
                "video width unknown: barcode square unusable".to_string()
            } else {
                format!("no pixel change within {OBSERVE_CAP_MS:.0} ms cap")
            },
        );
    }
    if real_speed_ms.is_none() {
        reasons.insert(
            format!("{tag}.resumeToRealSpeedMs"),
            format!("no +-5 % slope window within {OBSERVE_CAP_MS:.0} ms cap"),
        );
    }
    let deltas = counter_deltas(&counters_start, &end_map, reasons, &tag);
    let _ = player.close();
    drop(surface);
    let mut row = row_shell(step, repeat, &options, serde_json::json!(notes));
    row["loadedOk"] = serde_json::json!(true);
    row["resumeCommandError"] = serde_json::json!(resume_err);
    row["pauseCommandOk"] = serde_json::json!(pause_res.is_ok());
    row["pausedConfirmed"] = serde_json::json!(paused);
    row["mute"] = muted;
    row["baseline"] = serde_json::json!({
        "estimatedFrameNumber": efn_pre,
        "timePos": tp_pre,
        "square": square,
        "preScreenshotOk": pre_shot_ok,
    });
    row["resumeToFirstEfnChangeMs"] = serde_json::json!(first_efn_ms);
    row["resumeToFirstPixelChangeMs"] = serde_json::json!(first_pixel_ms);
    row["resumeToRealSpeedMs"] = serde_json::json!(real_speed_ms);
    row["counterDeltasFirst2s"] = serde_json::Value::Object(deltas);
    row["polls"] = serde_json::json!({
        "efn": efn_polls, "shots": shot_polls, "shotFailures": shot_failures,
        "decodeFailures": decode_failures, "efnPollCapMs": 50, "shotPeriodMs": SHOT_PERIOD_MS,
    });
    row["timePosSamplesAfterResume"] = serde_json::json!(
        tp_samples
            .iter()
            .map(|(a, b)| [a.round(), *b])
            .collect::<Vec<_>>()
    );
    row
}

fn budget(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

/// Bounded sleep that also drains mpv log events once per second.
fn nap(secs: Duration, deadline: Instant, inbox: &mut Inbox, errors: &mut Vec<String>) {
    let until = (Instant::now() + secs).min(deadline);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(250).min(budget(deadline)));
        for ev in inbox.try_drain() {
            if let PlayerEvent::Log(level, text) = &ev
                && (level == "error" || level == "warn")
            {
                errors.push(format!("mpv {level}: {}", text.trim()));
            }
        }
    }
}

fn pre_shot(player: &Player) -> (Option<[u32; barcode::BITS]>, usize, Option<String>) {
    let mut err = None;
    for attempt in 0..3 {
        match player.screenshot_raw_video(Duration::from_secs(8)) {
            Ok(f) => {
                let square = barcode::square_size(f.width);
                match barcode::cell_lumas(&f, square) {
                    Some(l) => return (Some(l), square, None),
                    None => err = Some(format!("attempt {attempt}: lumas undecodable")),
                }
            }
            Err(e) => err = Some(format!("attempt {attempt}: {e}")),
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    (None, 0, err.or_else(|| Some("no attempt made".to_string())))
}

struct Counters(Vec<Option<f64>>, Option<String>);

fn counters_snapshot(player: &Player) -> Counters {
    let mut vals = Vec::with_capacity(COUNTERS.len());
    let mut err: Option<String> = None;
    for name in COUNTERS {
        match player.get_property_double(name) {
            Ok(v) => vals.push(Some(v)),
            Err(e) => {
                if err.is_none() {
                    err = Some(format!("{name}: {e}"));
                }
                vals.push(None);
            }
        }
    }
    Counters(vals, err)
}

fn counter_deltas(
    start: &Counters,
    end: &Counters,
    reasons: &mut Reasons,
    tag: &str,
) -> serde_json::Map<String, serde_json::Value> {
    let mut out = serde_json::Map::new();
    for (i, name) in COUNTERS.iter().enumerate() {
        let (s, e) = (start.0[i], end.0[i]);
        if let (Some(sv), Some(ev)) = (s, e) {
            out.insert(
                (*name).to_string(),
                serde_json::json!({ "start": sv, "end": ev, "delta": ev - sv }),
            );
        } else {
            let why = start
                .1
                .clone()
                .or_else(|| end.1.clone())
                .unwrap_or_default();
            reasons.insert(format!("{tag}.counter.{name}"), why);
            out.insert(
                (*name).to_string(),
                serde_json::json!({ "start": s, "end": e, "delta": null }),
            );
        }
    }
    out
}

/// Read-back proof that a real-audio run is muted (volume=0, mute=yes).
fn mute_check(
    player: &Player,
    audible_ao: bool,
    reasons: &mut Reasons,
    tag: &str,
) -> serde_json::Value {
    let ao = player.get_property_string("ao").ok();
    let volume = player.get_property_double("volume").ok();
    let mute = player.get_property_flag("mute").ok();
    if audible_ao && !(mute == Some(true) && volume == Some(0.0)) {
        reasons.insert(
            format!("{tag}.muteVerified"),
            format!("read-back ao={ao:?} volume={volume:?} mute={mute:?}"),
        );
    }
    serde_json::json!({
        "ao": ao, "volume": volume, "mute": mute,
        "verified": if audible_ao {
            serde_json::json!(mute == Some(true) && volume == Some(0.0))
        } else { serde_json::Value::Null },
    })
}

fn row_shell(
    step: &PlanStep,
    repeat: u32,
    options: &[(&'static str, String)],
    notes: serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "file": step.file,
        "optionSet": step.combo,
        "pauseSeconds": step.pause_secs,
        "repeatIndex": repeat,
        "playSeconds": PLAY_SECONDS,
        "options": options.iter().map(|(k, v)| [k.to_string(), v.clone()]).collect::<Vec<_>>(),
        "loadedOk": false,
        "notes": notes,
    })
}

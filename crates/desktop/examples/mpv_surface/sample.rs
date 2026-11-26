//! Gate item 5 per-sample measurement (M8-R48): playback window counters
//! read at the start and the end (start/end/delta), fps means from repeated
//! estimated-vf-fps readings plus an independent frame-number delta rate,
//! CPU from system process times. Unavailable values are null with reason.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::events::PlayerEvent;
use crate::ffi::ProbeResult;
use crate::headless::Ctx;
use crate::metrics::{self, LatencyStats};
use crate::player::{Player, fixed_options};
use crate::report::measured_or_null;
use crate::seek;
use crate::window::{OffscreenSurface, SurfaceMode};

pub const PLAY_SECONDS: f64 = 30.0;
pub const PLAY_SECONDS_QUICK: f64 = 4.0;
/// Counter properties read before and after the playback window (MPR-01).
pub const COUNTERS: [&str; 4] = [
    "frame-drop-count",
    "decoder-frame-drop-count",
    "mistimed-frame-count",
    "vo-delayed-frame-count",
];

type Reasons = BTreeMap<String, String>;

/// One counter snapshot; `vals` per property, `errs` first failure reason.
struct Snapshot {
    vals: Vec<Option<f64>>,
    errs: Vec<Option<String>>,
}

fn snapshot(player: &Player) -> Snapshot {
    let mut vals = Vec::with_capacity(COUNTERS.len());
    let mut errs = Vec::with_capacity(COUNTERS.len());
    for name in COUNTERS {
        match player.get_property_double(name) {
            Ok(v) => {
                vals.push(Some(v));
                errs.push(None);
            }
            Err(e) => {
                vals.push(None);
                errs.push(Some(e.to_string()));
            }
        }
    }
    Snapshot { vals, errs }
}

fn counters_json(
    start: &Snapshot,
    end: &Snapshot,
    reasons: &mut Reasons,
    name: &str,
) -> serde_json::Map<String, serde_json::Value> {
    let mut out = serde_json::Map::new();
    let key = |k: &'static str| format!("{name}.{k}");
    for (i, &cname) in COUNTERS.iter().enumerate() {
        let (s, e) = (start.vals[i], end.vals[i]);
        if let (Some(sv), Some(ev)) = (s, e) {
            out.insert(
                cname.to_string(),
                serde_json::json!({ "start": sv, "end": ev, "delta": ev - sv }),
            );
        } else {
            let reason = start.errs[i]
                .clone()
                .or_else(|| end.errs[i].clone())
                .unwrap_or_default();
            reasons.insert(key(cname), reason);
            out.insert(
                cname.to_string(),
                serde_json::json!({ "start": s, "end": e, "delta": null }),
            );
        }
    }
    out
}

/// All item-5 fields plus the item-4 seek rows for one sample file.
pub fn probe_sample(
    ctx: &mut Ctx,
    file: &Path,
    name: &str,
    rollup: &mut serde_json::Map<String, serde_json::Value>,
) -> ProbeResult<serde_json::Value> {
    let sha = crate::digest::sha256_hex_of_file(file)?;
    let surface = OffscreenSurface::create(SurfaceMode::Offscreen, 1920, 1080)
        .map_err(crate::ffi::ProbeError::Win32)?;
    let (player, mut inbox) = Player::new(ctx.lib.clone(), &fixed_options(true), surface.wid())?;
    player.observe_property("pause", crate::ffi::MPV_FORMAT_FLAG)?;
    let loaded = player
        .command(&["loadfile", &file.to_string_lossy()])
        .and_then(|()| {
            ctx.wait(&mut inbox, seek::SEEK_WAIT, |ev| {
                matches!(ev, PlayerEvent::FileLoaded)
            })
        });
    if let Err(e) = loaded {
        ctx.drain(&mut inbox);
        let _ = player.close();
        drop(surface);
        ctx.note(&format!("{name}: loadfile wait failed: {e}"));
        return Err(e);
    }
    let duration = player
        .get_property_double("duration")
        .map(|d| if d.is_finite() { d.max(0.0) } else { 0.0 })
        .unwrap_or(0.0);
    let mut reasons: Reasons = BTreeMap::new();
    let (fps, fps_source) = match metrics::read_fps(&player) {
        Ok(pair) => (Some(pair.0), Some(pair.1)),
        Err(e) => {
            reasons.insert(format!("{name}.fps"), e.to_string());
            (None, None)
        }
    };
    // dwidth may still be unset right after file-loaded; fall back to
    // video-params and retry during the playback window (the square pitch
    // for the barcode depends on it: 64 px < 3000, 128 px for 4K).
    let pick_size = |p: &Player| -> Option<(i64, i64)> {
        if let (Ok(w), Ok(h)) = (p.get_property_int("dwidth"), p.get_property_int("dheight")) {
            return Some((w, h));
        }
        let vp = p.get_property_node("video-params").ok()?;
        let w = vp.get("w").and_then(|v| v.as_f64()).map(|f| f as i64)?;
        let h = vp.get("h").and_then(|v| v.as_f64()).map(|f| f as i64)?;
        Some((w, h))
    };
    let mut size = pick_size(&player);
    let (mpv_version, gpu_adapter) = (
        player.get_property_string("mpv-version").ok(),
        player.get_property_string("current-gpu").ok(),
    );
    if gpu_adapter.is_none() {
        reasons.insert(
            format!("{name}.currentGpu"),
            "mpv build exposes no gpu adapter property or log line".into(),
        );
    }

    // --- playback window (M8-R48): counters bracket the window, fps means ---
    let play_seconds = if ctx.quick {
        PLAY_SECONDS_QUICK
    } else {
        PLAY_SECONDS
    };
    player.set_property_string("pause", "no")?;
    let cpu0 = metrics::process_cpu_snapshot()?;
    let start = snapshot(&player);
    let frame0 = player.get_property_double("estimated-frame-number").ok();
    let mut vf_sum = 0.0f64;
    let mut vf_n = 0usize;
    let mut display_fps_last = None;
    let mut vo_delayed_true_polls = 0usize;
    let mut polls = 0usize;
    let mut vo_delayed_err = None;
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs_f64(play_seconds) {
        ctx.check()?;
        std::thread::sleep(Duration::from_millis(250));
        surface.pump();
        ctx.drain(&mut inbox);
        polls += 1;
        if size.is_none() {
            size = pick_size(&player);
        }
        if let Ok(v) = player.get_property_double("estimated-vf-fps")
            && v > 0.0
            && v.is_finite()
        {
            vf_sum += v;
            vf_n += 1;
        }
        if let Ok(v) = player.get_property_double("display-fps")
            && v > 0.0
            && v.is_finite()
        {
            display_fps_last = Some(v);
        }
        match player.get_property_flag("vo-delayed") {
            Ok(true) => vo_delayed_true_polls += 1,
            Ok(false) => {}
            Err(e) => {
                if vo_delayed_err.is_none() {
                    vo_delayed_err = Some(e.to_string());
                }
            }
        }
    }
    let elapsed = t0.elapsed().as_secs_f64();
    let (width, height) = (size.map(|(w, _)| w), size.map(|(_, h)| h));
    if size.is_none() {
        reasons.insert(
            format!("{name}.width/height"),
            "dwidth/dheight and video-params never reported".into(),
        );
    }
    let end = snapshot(&player);
    let frame1 = player.get_property_double("estimated-frame-number").ok();
    let cpu1 = metrics::process_cpu_snapshot()?;
    let (per_core, machine) = metrics::cpu_percent(&cpu0, &cpu1, metrics::cpu_count());
    let hwdec_current = player.get_property_string("hwdec-current").ok();
    let counters = counters_json(&start, &end, &mut reasons, name);
    let counter_of =
        |cname: &str| -> Option<f64> { counters.get(cname).and_then(|c| c["delta"].as_f64()) };
    if let Some(e) = vo_delayed_err {
        reasons.insert(format!("{name}.vo-delayed-flag"), e);
    }
    let vf_mean = if vf_n > 0 {
        Some(vf_sum / vf_n as f64)
    } else {
        None
    };
    if vf_mean.is_none() {
        reasons.insert(
            format!("{name}.measuredFps.vfMean"),
            "no estimated-vf-fps reading".into(),
        );
    }
    let frame_rate = match (frame0, frame1) {
        (Some(a), Some(b)) if elapsed > 0.0 => Some((b - a) / elapsed),
        _ => {
            reasons.insert(
                format!("{name}.measuredFps.frameNumberDelta"),
                "estimated-frame-number unavailable or window too short".into(),
            );
            None
        }
    };
    let lat_stats = |seeks: &Vec<serde_json::Value>| -> Option<serde_json::Value> {
        let l: Vec<f64> = seeks
            .iter()
            .filter_map(|s| s["latencyMs"].as_f64())
            .collect();
        LatencyStats::from_millis(&l).map(|s| s.to_json())
    };

    // --- item 4: barcode-verified seeks (M8-R47) ---
    player.set_property_string("pause", "yes")?;
    let control_latency =
        seek::measure_control_latency(ctx, &player, &mut inbox, &mut reasons, name);
    let seeks = seek::probe_seeks(
        ctx,
        &player,
        &mut inbox,
        &surface,
        name,
        &mut reasons,
        fps,
        duration,
        width,
    );
    let track_evidence = lat_stats(&seeks);
    let tracks_json = if name.ends_with(".mkv") {
        probe_tracks(ctx, &player).ok()
    } else {
        None
    };
    player.close()?;
    drop(surface);

    let (drift, regress, decoded) = metrics::score_seeks(&seeks);
    let n = seeks.len();
    let drops = counter_of("frame-drop-count");
    let delayed = counter_of("vo-delayed-frame-count");
    let item4_pass = n > 0 && decoded == n && drift == 0 && regress == 0;
    let mut rk = BTreeMap::new();
    let drops_v = measured_or_null(
        drops.map(|v| serde_json::json!(v)),
        "frame-drop-count delta",
        &mut rk,
    );
    let delayed_v = measured_or_null(
        delayed.map(|v| serde_json::json!(v)),
        "vo-delayed-frame-count delta",
        &mut rk,
    );
    for (k, v) in rk {
        reasons.insert(format!("{name}.{k}"), v);
    }
    rollup.insert(name.to_string(), serde_json::json!({
        "pass": item4_pass, "decoded": decoded, "driftForward": drift, "regressBackward": regress,
        "seekLatencyMs": track_evidence,
    }));
    Ok(serde_json::json!({
        "file": file.to_string_lossy(), "sha256": sha,
        "width": width, "height": height,
        "fps": fps.map(|f| (f * 1000.0).round() / 1000.0), "fpsSource": fps_source,
        "durationMs": (duration * 1000.0).round() as i64,
        "mpvVersion": mpv_version, "currentGpu": gpu_adapter,
        "hwdecCurrent": hwdec_current,
        "drops": drops_v, "delayed": delayed_v,
        "counters": serde_json::Value::Object(counters),
        "delayedTruePolls": vo_delayed_true_polls, "polls": polls,
        "displayFps": display_fps_last,
        "measuredFps": {
            "vfWindowMean": vf_mean.map(|v| (v * 1000.0).round() / 1000.0),
            "frameNumberDeltaPerSec": frame_rate.map(|v| (v * 1000.0).round() / 1000.0),
        },
        "cpu": { "perCorePercent": per_core, "machinePercent": machine },
        "seek": seeks,
        "controlLatency": control_latency,
        "tracks": tracks_json,
        "item4": {
            "pass": item4_pass, "decoded": decoded, "driftForward": drift, "regressBackward": regress,
            "rule": "shown == target ± 1 frame for all seeks, no backward jumps (M8-R47)",
        },
        "unmeasuredReasons": reasons,
    }))
}

/// Audio/subtitle track switch evidence for the mkv sample (M8-R50 input).
pub fn probe_tracks(ctx: &mut Ctx, player: &Player) -> ProbeResult<serde_json::Value> {
    let before = player.get_property_node("track-list")?;
    let mut applied = serde_json::Map::new();
    let targets = [
        (
            "aid",
            metrics::track_ids(&before, "audio")
                .into_iter()
                .find(|i| *i != 1),
        ),
        ("sid", metrics::track_ids(&before, "sub").into_iter().next()),
    ];
    for (prop, id) in targets {
        let Some(id) = id else { continue };
        let r = player.set_property_string(prop, &id.to_string());
        applied.insert(
            format!("{prop}={id}"),
            serde_json::json!({ "ok": r.is_ok(), "error": r.err().map(|e| e.to_string()) }),
        );
    }
    std::thread::sleep(Duration::from_millis(400));
    ctx.check()?;
    let after = player.get_property_node("track-list")?;
    Ok(serde_json::json!({
        "trackList": before,
        "selectionApplied": applied,
        "after": {
            "audioSelected": metrics::selected_ids(&after, "audio"),
            "subSelected": metrics::selected_ids(&after, "sub"),
        },
        "subVisibility": player.get_property_flag("sub-visibility").ok(),
    }))
}

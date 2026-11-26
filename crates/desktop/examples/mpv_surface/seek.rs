//! Gate item 4/5 interaction evidence (M8-R47, M8-R48): fixed-seed random
//! seeks with barcode readback, and pause-command -> property-change latency.
//! Latencies are raw millisecond deltas measured with QueryPerformanceCounter.

use std::time::{Duration, Instant};

use crate::barcode;
use crate::events::{Inbox, PlayerEvent};
use crate::headless::Ctx;
use crate::metrics;
use crate::player::Player;
use crate::window::OffscreenSurface;

pub type Reasons = std::collections::BTreeMap<String, String>;

/// Fixed seed and counts for the M8-R47 seek evidence (50 random targets,
/// no backward jumps). Each seek: absolute+exact, wait playback-restart,
/// screenshot-raw, decode the 14 squares; time-pos is auxiliary only.
pub const SEEKS: usize = 50;
pub const SEEKS_QUICK: usize = 3;
pub const SEEK_WAIT: Duration = Duration::from_secs(20);
pub const CONTROL_WAIT: Duration = Duration::from_secs(3);
pub const EVENT_WAIT: Duration = Duration::from_millis(800);
pub const CONTROL_ROUNDS: usize = 10;
pub const CONTROL_ROUNDS_QUICK: usize = 2;

#[allow(clippy::too_many_arguments)]
pub fn probe_seeks(
    ctx: &mut Ctx,
    player: &Player,
    inbox: &mut Inbox,
    surface: &OffscreenSurface,
    name: &str,
    reasons: &mut Reasons,
    fps: Option<f64>,
    duration: f64,
    width: Option<i64>,
) -> Vec<serde_json::Value> {
    let Some(width) = width else {
        reasons.insert(
            format!("{name}.item4"),
            "video width never reported: barcode square size unknown, pixel judgement not measurable (M8-R53)".into(),
        );
        return Vec::new();
    };
    let n = if ctx.quick { SEEKS_QUICK } else { SEEKS };
    let mut rng = metrics::Lcg(metrics::Lcg::SEEK_SEED);
    let dur_ms = (duration * 1000.0) as i64;
    let mut seeks = Vec::with_capacity(n);
    for _ in 0..n {
        if ctx.check().is_err() {
            break;
        }
        let target_ms = if dur_ms > 2000 {
            rng.range(500, dur_ms - 500)
        } else {
            0
        };
        let t_seek = metrics::qpc_now();
        let seek_str = format!("{:.5}", target_ms as f64 / 1000.0);
        let reply = player.command_async(&["seek", &seek_str, "absolute", "exact"], SEEK_WAIT);
        let restart = ctx.wait(inbox, SEEK_WAIT, |ev| {
            matches!(ev, PlayerEvent::PlaybackRestart)
        });
        let latency_ms = if restart.is_ok() {
            metrics::millis_between(t_seek, metrics::qpc_now(), metrics::qpc_frequency())
        } else {
            f64::NAN
        };
        // Settle before the readback: gpu-next reconfigures (HLSL translate,
        // dither) right after playback-restart; racing that window was the
        // flaky crash site in the first full runs.
        std::thread::sleep(Duration::from_millis(150));
        let (mut shown, mut shown_err) = (None, None);
        match player.screenshot_raw_video(ctx.bounded(SEEK_WAIT).duration_since(Instant::now())) {
            Ok(frame) => match barcode::decode_screenshot(&frame, barcode::square_size(width)) {
                Some(v) => shown = Some(v),
                None => shown_err = Some("barcode inside luma uncertainty band".to_string()),
            },
            Err(e) => shown_err = Some(e.to_string()),
        }
        let time_pos = player.get_property_double("time-pos").ok();
        ctx.drain(inbox);
        surface.pump();
        let target_frame = fps.map(|f| (target_ms as f64 / 1000.0 * f).floor() as i64);
        seeks.push(serde_json::json!({
            "targetMs": target_ms,
            "targetFrame": target_frame,
            "shownFrame": shown,
            "shownError": shown_err,
            "timePos": time_pos,
            "latencyMs": if latency_ms.is_nan() { serde_json::Value::Null } else { serde_json::json!(latency_ms) },
            "restartError": restart.as_ref().err().map(|e| e.to_string()),
            "replyError": reply.err().map(|e| e.to_string()),
        }));
    }
    if seeks.iter().any(|s| !s["shownFrame"].is_number()) {
        reasons.insert(
            format!("{name}.shownFrame"),
            "at least one screenshot/barcode read failed (see seek[].shownError)".into(),
        );
    }
    seeks
}

/// Pause-command -> property-change latency (M8-R48), measured two ways per
/// toggle: the observed-property event stream and synchronous 5 ms polling.
/// The event stream proved unreliable on the 30 fps/4K samples (no event
/// within its window although the value changed), so both are reported and
/// `poll` is the headline figure; the miss counts stay visible.
pub fn measure_control_latency(
    ctx: &mut Ctx,
    player: &Player,
    inbox: &mut Inbox,
    reasons: &mut Reasons,
    name: &str,
) -> Option<serde_json::Value> {
    let rounds = if ctx.quick {
        CONTROL_ROUNDS_QUICK
    } else {
        CONTROL_ROUNDS
    };
    let mut ev_hits = 0usize;
    let mut poll_ms = Vec::new();
    let mut ev_miss = 0usize;
    for i in 0..rounds {
        let want = if i % 2 == 0 { "no" } else { "yes" };
        let target = want == "yes";
        ctx.drain(inbox);
        let t0 = metrics::qpc_now();
        if player.set_property_string("pause", want).is_err() {
            reasons.insert(format!("{name}.controlLatency"), "set pause failed".into());
            return None;
        }
        let deadline = Instant::now() + CONTROL_WAIT;
        while Instant::now() < deadline {
            if player.get_property_flag("pause").ok() == Some(target) {
                poll_ms.push(metrics::millis_between(
                    t0,
                    metrics::qpc_now(),
                    metrics::qpc_frequency(),
                ));
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // Then check whether the observed-property event stream delivered
        // this change (its own short window; misses are counted).
        ctx.drain(inbox);
        let got_event = ctx
            .wait(inbox, EVENT_WAIT, |ev| {
                matches!(ev, PlayerEvent::Property(n, v)
                    if n == "pause" && v == &serde_json::json!(target))
            })
            .is_ok();
        if got_event {
            ev_hits += 1; // presence only; timing comes from the poll path
        } else {
            ev_miss += 1;
        }
    }
    if poll_ms.is_empty() {
        reasons.insert(
            format!("{name}.controlLatency"),
            "pause never changed".into(),
        );
        return None;
    }
    if ev_miss > 0 {
        reasons.insert(
            format!("{name}.controlLatency.eventMiss"),
            format!("{ev_miss} of {rounds} toggles delivered no observed-property event in time"),
        );
    }
    let mut out = serde_json::Map::new();
    out.insert(
        "poll".into(),
        metrics::LatencyStats::from_millis(&poll_ms)?.to_json(),
    );
    out.insert("eventHits".into(), serde_json::json!(ev_hits));
    out.insert("eventMisses".into(), serde_json::json!(ev_miss));
    out.insert("rounds".into(), serde_json::json!(rounds));
    Some(serde_json::Value::Object(out))
}

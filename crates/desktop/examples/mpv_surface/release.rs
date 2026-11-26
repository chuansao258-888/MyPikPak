//! Gate item 7 (M8-R49): 20 rounds of surface -> play -> seek -> close with
//! per-round release checks. The authoritative rule is evaluated after
//! close() has returned: a command issued then must error. The concurrent
//! poller stays for crash detection and its collisions are reported as
//! information only (a command that legitimately completed before close
//! began is not a violation — this ambiguity caused the 18/20 round count
//! in an earlier run).

use std::time::{Duration, Instant};

use crate::events::PlayerEvent;
use crate::ffi::{ProbeError, ProbeResult};
use crate::headless::Ctx;
use crate::metrics::{self, ProcessCounts};
use crate::player::{Player, fixed_options};
use crate::seek::SEEK_WAIT;
use crate::window::{OffscreenSurface, SurfaceMode};

pub const RELEASE_ROUNDS: usize = 20;
pub const RELEASE_ROUNDS_QUICK: usize = 1;
pub const RELEASE_PLAY_SECONDS: f64 = 2.0;

pub fn probe_release(ctx: &mut Ctx) -> ProbeResult<(Vec<serde_json::Value>, serde_json::Value)> {
    let rounds = if ctx.quick {
        RELEASE_ROUNDS_QUICK
    } else {
        RELEASE_ROUNDS
    };
    let file = ctx.samples_dir.join("h264_1080p60.mp4");
    let mut out = Vec::new();
    let mut counts: Vec<ProcessCounts> = Vec::new();
    let mut collisions = 0usize;
    for round in 0..rounds {
        ctx.check()?;
        let row = probe_round(ctx, &file, round + 1, &mut counts)?;
        collisions += usize::from(row["commandsBeforeClose"].as_i64().unwrap_or(0) > 0);
        out.push(row);
    }
    let growth = metrics::growth_verdicts(&counts);
    let growth_pass = growth
        .as_object()
        .map(|m| m.values().all(|v| v["pass"].as_bool() == Some(true)))
        .unwrap_or(false);
    let per_round_ok = out.iter().all(|r| {
        r["terminateCalls"] == 1
            && r["eventThreadJoined"] == true
            && r["hwndInvalidAfterClose"] == true
            && r["secondCloseNoOp"] == true
            && r["postCloseCommandErrored"] == true
            && r["closeResultOk"] == true
    });
    Ok((
        out,
        serde_json::json!({
            "pass": per_round_ok && growth_pass,
            "rounds": rounds,
            "roundsWithConcurrentCollisions": collisions,
            "growth": growth,
            "rule": "one terminate_destroy per round, event thread joined, HWND invalid after \
                     surface drop, second close no-op, and a command issued after close() \
                     returned errors (M8-R49); concurrent commands only watch for crashes",
        }),
    ))
}

fn probe_round(
    ctx: &mut Ctx,
    file: &std::path::Path,
    round: usize,
    counts: &mut Vec<ProcessCounts>,
) -> ProbeResult<serde_json::Value> {
    let surface =
        OffscreenSurface::create(SurfaceMode::Offscreen, 1920, 1080).map_err(ProbeError::Win32)?;
    let wid = surface.wid();
    let (player, mut inbox) = Player::new(ctx.lib.clone(), &fixed_options(true), wid)?;
    player.command(&["loadfile", &file.to_string_lossy()])?;
    let _ = ctx.wait(&mut inbox, SEEK_WAIT, |ev| {
        matches!(ev, PlayerEvent::FileLoaded)
    });
    player.set_property_string("pause", "no")?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs_f64(RELEASE_PLAY_SECONDS) {
        std::thread::sleep(Duration::from_millis(100));
        surface.pump();
        ctx.drain(&mut inbox);
        ctx.check()?;
    }
    let _ = player.command_async(&["seek", "1.5", "absolute", "exact"], SEEK_WAIT);
    let _ = ctx.wait(&mut inbox, SEEK_WAIT, |ev| {
        matches!(ev, PlayerEvent::PlaybackRestart)
    });
    ctx.drain(&mut inbox);
    // Concurrent commands during close: crash detection only. No call may
    // panic or crash; whether a call sees an error depends on interleaving.
    let (close_ok, commands_before_close) = std::thread::scope(|scope| {
        let closer = scope.spawn(|| player.close());
        let counter = scope.spawn(|| {
            // A panic or crash here aborts the process; a completed or
            // errored call is acceptable either way (information only).
            let mut issued = 0usize;
            while !player.event_thread_joined() {
                issued += 1;
                let _ = player.command_async(&["seek", "2.0", "absolute", "exact"], SEEK_WAIT);
            }
            issued
        });
        let closed = matches!(closer.join(), Ok(Ok(())));
        (closed, counter.join().expect("collision poller panicked"))
    });
    let terminate_calls = player.terminate_calls();
    let event_thread_joined = player.event_thread_joined();
    let second_close_noop = player.close().is_ok();
    // The authoritative M8-R49 check: the player is fully closed now, so
    // this command must return an error, never a crash, in every round.
    let post = player.command(&["seek", "2.5", "absolute", "exact"]);
    let post_close_errored = post.is_err();
    drop(player);
    drop(surface);
    let hwnd_alive_after = crate::surface::is_window(wid);
    let c = metrics::process_counts()?;
    counts.push(c);
    Ok(serde_json::json!({
        "round": round,
        "terminateCalls": terminate_calls,
        "eventThreadJoined": event_thread_joined,
        "secondCloseNoOp": second_close_noop,
        "postCloseCommandErrored": post_close_errored,
        "closeResultOk": close_ok,
        "commandsBeforeClose": commands_before_close,
        "hwndInvalidAfterClose": !hwnd_alive_after,
        "counts": {
            "threads": c.threads,
            "handles": c.handles,
            "userObjects": c.user_objects,
            "gdiObjects": c.gdi_objects,
        },
    }))
}

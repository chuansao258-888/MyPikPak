//! Headless gate orchestration: run identity, watchdog + silent-probe guard
//! (M8-R52), the sample loop (items 4/5) and the release rounds (item 7).
//! All numbers come from mpv properties, screenshots or system counters.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::digest;
use crate::events::{Inbox, PlayerEvent};
use crate::ffi::{MpvApi, MpvLib, ProbeError, ProbeResult};
use crate::metrics;
use crate::release;
use crate::report::{ParsedArgs, ReportBuilder};
use crate::sample;
use crate::surface::Guard;

pub const WATCHDOG_LIMIT: Duration = Duration::from_secs(10 * 60);

pub struct Ctx {
    pub lib: Arc<MpvLib>,
    pub samples_dir: PathBuf,
    pub quick: bool,
    pub deadline: Instant,
    pub guard: Guard,
    pub log: Option<fs::File>,
    pub errors: Vec<String>,
}

impl Ctx {
    /// Guard/watchdog check (M8-R52): abort on any violation.
    pub fn check(&self) -> ProbeResult<()> {
        if self.guard.fired.load(Ordering::SeqCst) || Instant::now() >= self.deadline {
            return Err(ProbeError::Aborted);
        }
        Ok(())
    }

    pub fn bounded(&self, step: Duration) -> Instant {
        let now = Instant::now();
        now + step.min(self.deadline.saturating_duration_since(now))
    }

    pub fn wait(
        &self,
        inbox: &mut Inbox,
        step: Duration,
        pred: impl Fn(&PlayerEvent) -> bool,
    ) -> ProbeResult<PlayerEvent> {
        let deadline = self.bounded(step);
        inbox.wait_for(&pred, deadline)
    }

    pub fn note(&mut self, msg: &str) {
        if self.errors.len() < 100 {
            self.errors.push(msg.to_string());
        }
    }

    pub fn drain(&mut self, inbox: &mut Inbox) {
        for ev in inbox.try_drain() {
            if let PlayerEvent::Log(level, text) = &ev {
                if level == "error" || level == "warn" {
                    self.note(&format!("mpv {level}: {}", text.trim()));
                }
                if let Some(log) = self.log.as_mut() {
                    let _ = writeln!(log, "[{level}] {text}");
                }
            }
        }
    }
}

pub fn run(args: &ParsedArgs, builder: &mut ReportBuilder) -> ProbeResult<()> {
    let out_dir = args
        .probe_json
        .as_ref()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| args.samples.clone());
    let log_path = out_dir.join(format!("log-{}.mpv.log", builder.run_id));
    let lib = MpvLib::load(&args.libmpv, crate::ffi::REGISTERED_DLL_SHA256)?;
    let mut ctx = Ctx {
        lib,
        samples_dir: args.samples.clone(),
        quick: args.quick,
        deadline: Instant::now() + WATCHDOG_LIMIT,
        guard: Guard::start(),
        log: fs::File::create(&log_path).ok(),
        errors: Vec::new(),
    };
    fill_environment(&ctx, builder, &log_path);
    let outcome = probe(&mut ctx, builder);
    let fired = ctx.guard.fired.load(Ordering::SeqCst);
    builder.gate.insert(
        "windowGuard".into(),
        serde_json::json!({
            "fired": fired,
            "intervalMs": 100,
            "watchdogSeconds": WATCHDOG_LIMIT.as_secs(),
            "action": if fired { "probe terminated, exit code 3 (M8-R52)" } else { "none" },
        }),
    );
    builder.errors.append(&mut ctx.errors);
    outcome
}

fn probe(ctx: &mut Ctx, builder: &mut ReportBuilder) -> ProbeResult<()> {
    let mut files = sample_files(&ctx.samples_dir);
    if ctx.quick {
        // --quick: first sample only, keeping the smoke run under ~20 s.
        files.truncate(1);
    }
    let mut rollup = serde_json::Map::new();
    for file in &files {
        ctx.check()?;
        let name = file
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_string();
        match sample::probe_sample(ctx, file, &name, &mut rollup) {
            Ok(json) => builder.samples.push(json),
            Err(e) => {
                ctx.note(&format!("sample {name}: {e}"));
                builder.mark_blocked("item5", &format!("sample {name} failed: {e}"));
            }
        }
    }
    capture_env_optional(builder);
    // Gate item 4 (M8-R47): every sample needs complete barcode evidence.
    let all_decoded = !builder.samples.is_empty()
        && builder.samples.iter().all(|s| {
            s["seek"]
                .as_array()
                .is_some_and(|a| !a.is_empty() && a.iter().all(|x| x["shownFrame"].is_number()))
        });
    if !all_decoded {
        builder.mark_blocked(
            "item4",
            "barcode pixel evidence missing for at least one seek (M8-R53: no invented data)",
        );
    }
    let pass = all_decoded
        && builder
            .samples
            .iter()
            .all(|s| s["item4"]["pass"].as_bool() == Some(true));
    builder.gate.insert(
        "item4SeekExact".into(),
        serde_json::json!({ "pass": pass, "perSample": rollup }),
    );
    match release::probe_release(ctx) {
        Ok((rows, verdict)) => {
            builder.release = rows;
            builder.gate.insert("item7ReleaseOnce".into(), verdict);
        }
        Err(e) => {
            ctx.note(&format!("release probe: {e}"));
            builder.mark_blocked("item7", &format!("release probe failed: {e}"));
        }
    }
    // Gate items 1, 2, 3 and 6 are manual user actions in visible mode (M8-R4).
    for item in [
        "item1SurfaceRender",
        "item2Dpi",
        "item3FullscreenFocus",
        "item6WebView2Coexist",
    ] {
        builder.gate.insert(
            item.into(),
            serde_json::json!({ "mode": "manual-visible-user-action", "pass": null }),
        );
    }
    Ok(())
}

fn fill_environment(ctx: &Ctx, builder: &mut ReportBuilder, log_path: &Path) {
    let exe_sha = std::env::current_exe()
        .ok()
        .and_then(|p| digest::sha256_hex_of_file(&p).ok());
    let mut exe_reason = std::collections::BTreeMap::new();
    let exe_value = crate::report::measured_or_null(
        exe_sha.map(|s| serde_json::json!(s)),
        "exeSha256",
        &mut exe_reason,
    );
    let entries = [
        ("osBuild", serde_json::json!(metrics::os_build())),
        (
            "cpu",
            serde_json::json!({ "model": metrics::cpu_model(), "cores": metrics::cpu_count() }),
        ),
        ("dllSha256", serde_json::json!(ctx.lib.sha256)),
        ("exeSha256", exe_value),
        (
            "clientApiVersion",
            serde_json::json!(ctx.lib.client_api_version()),
        ),
        ("windowMode", serde_json::json!("offscreen-popup")),
        (
            "windowModeNote",
            serde_json::json!(
                "offscreen WS_POPUP, SW_SHOWNOACTIVATE, never taskbar; off-screen presentation                  may be throttled and inflate dropped frames (M8-R48)"
            ),
        ),
        ("gpuAdapter", serde_json::Value::Null),
        ("mpvVersion", serde_json::Value::Null),
        ("mpvLog", serde_json::json!(log_path.to_string_lossy())),
    ];
    for (key, value) in entries {
        builder.environment.insert(key.into(), value);
    }
    for (k, v) in exe_reason {
        builder.note_unmeasured(&format!("environment.{k}"), &v);
    }
}

/// Copies the first successful mpv-version / current-gpu reads into the
/// environment block (raw values only; a null stays null with a reason).
pub fn capture_env_optional(builder: &mut ReportBuilder) {
    for (key, env_key, why_key, why) in [
        (
            "mpvVersion",
            "mpvVersion",
            "environment.mpvVersion",
            "no sample reported mpv-version",
        ),
        (
            "currentGpu",
            "gpuAdapter",
            "environment.gpuAdapter",
            "mpv build reports no gpu adapter property or log line",
        ),
    ] {
        match builder.samples.iter().find_map(|s| s[key].as_str()) {
            Some(v) => {
                builder
                    .environment
                    .insert(env_key.into(), serde_json::json!(v));
            }
            None => builder.note_unmeasured(why_key, why),
        }
    }
}

fn sample_files(dir: &Path) -> Vec<PathBuf> {
    [
        "h264_1080p60.mp4",
        "h264_1080p60_tracks.mkv",
        "h264_vertical_1080x1920p30.mp4",
        "hevc_2160p60.mp4",
    ]
    .into_iter()
    .map(|n| dir.join(n))
    .filter(|p| p.exists())
    .collect()
}

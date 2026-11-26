//! Resume-probe plan tables, mpv option-override helpers and the read-only
//! power/GPU environment collector (resume round; the existing probe modes
//! do not use anything in this file).

use std::os::windows::process::CommandExt;
use std::process::Command;

use crate::player::fixed_options;

/// One measured option set: a label plus overrides applied on top of the
/// official fixed options (fixed_options(true)).
pub struct Combo {
    pub label: &'static str,
    pub overrides: &'static [(&'static str, &'static str)],
    /// True when this set uses a real audio device; the probe must then
    /// prove mute=yes and volume=0 were applied (no audible sound).
    pub audible_ao: bool,
}

/// Mute hardening for every real-ao combo: volume=0 + mute=yes before
/// playback; the resume row records the read-back values.
const WASAPI: &[(&str, &str)] = &[("ao", "wasapi"), ("volume", "0"), ("mute", "yes")];

pub fn combos() -> Vec<Combo> {
    let wasapi: Vec<(&str, &str)> = WASAPI.to_vec();
    let mut silence = wasapi.clone();
    silence.push(("audio-stream-silence", "yes"));
    let mut gapless = wasapi.clone();
    gapless.push(("gapless-audio", "yes"));
    let mut sync_audio = wasapi.clone();
    sync_audio.push(("video-sync", "audio"));
    let mut sync_resample = wasapi.clone();
    sync_resample.push(("video-sync", "display-resample"));
    Vec::from([
        Combo {
            label: "baseline",
            overrides: &[],
            audible_ao: false,
        },
        Combo {
            label: "wasapi-muted",
            overrides: WASAPI,
            audible_ao: true,
        },
        Combo {
            label: "wasapi-muted-silence",
            overrides: leak(&silence),
            audible_ao: true,
        },
        Combo {
            label: "wasapi-muted-gapless",
            overrides: leak(&gapless),
            audible_ao: true,
        },
        Combo {
            label: "lavc-threads-4",
            overrides: leak(&[("vd-lavc-threads", "4")]),
            audible_ao: false,
        },
        Combo {
            label: "hwdec-no",
            overrides: leak(&[("hwdec", "no")]),
            audible_ao: false,
        },
        Combo {
            label: "sync-audio",
            overrides: leak(&sync_audio),
            audible_ao: true,
        },
        Combo {
            label: "sync-display-resample",
            overrides: leak(&sync_resample),
            audible_ao: true,
        },
    ])
}

/// The probe process lives for one phase only; extending short-lived
/// override vectors to 'static is safe there (no leak growth: called once).
fn leak(v: &[(&'static str, &'static str)]) -> &'static [(&'static str, &'static str)] {
    Box::leak(v.to_vec().into_boxed_slice())
}

/// Replaces matching keys in the official option list (never appends a
/// duplicate) and returns the resolved list for one player instance.
pub fn apply_overrides(overrides: &[(&'static str, &'static str)]) -> Vec<(&'static str, String)> {
    let mut base = fixed_options(true);
    for (k, v) in overrides {
        if let Some(slot) = base.iter_mut().find(|(bk, _)| *bk == *k) {
            slot.1 = (*v).to_string();
        } else {
            base.push((k, (*v).to_string()));
        }
    }
    base
}

/// One planned measurement series: file x pause length x repeats x combo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanStep {
    pub file: &'static str,
    pub pause_secs: u64,
    pub repeats: u32,
    pub combo: &'static str,
}

const MAIN_WAITS: [(u64, u32); 3] = [(5, 3), (30, 3), (120, 1)];

/// Pure phase table. p1..p3: the three main files on the baseline option
/// set; p4..p7: the h264/pause-30 s option matrix (the baseline row of the
/// matrix is the p1 30 s data, not re-run). "all" = every phase in order.
pub fn phase_plan(phase: &str) -> Vec<PlanStep> {
    let main = |file: &'static str| -> Vec<PlanStep> {
        MAIN_WAITS
            .iter()
            .flat_map(|(w, r)| (0..*r).map(move |i| (i, *w)))
            .map(|(_, w)| PlanStep {
                file,
                pause_secs: w,
                repeats: 1,
                combo: "baseline",
            })
            .collect()
    };
    let matrix_steps = |combos: &[&'static str]| -> Vec<PlanStep> {
        combos
            .iter()
            .flat_map(|c| (0..3).map(move |i| (*c, i)))
            .map(|(c, _)| PlanStep {
                file: "h264_1080p60.mp4",
                pause_secs: 30,
                repeats: 1,
                combo: c,
            })
            .collect()
    };
    let mut phases = std::collections::BTreeMap::<&str, Vec<PlanStep>>::new();
    phases.insert("p1", main("h264_1080p60.mp4"));
    phases.insert("p2", main("h264_vertical_1080x1920p30.mp4"));
    phases.insert("p3", main("hevc_2160p60.mp4"));
    phases.insert(
        "p4",
        matrix_steps(&["wasapi-muted", "wasapi-muted-silence"]),
    );
    phases.insert(
        "p5",
        matrix_steps(&["wasapi-muted-gapless", "lavc-threads-4"]),
    );
    phases.insert("p6", matrix_steps(&["hwdec-no", "sync-audio"]));
    phases.insert("p7", matrix_steps(&["sync-display-resample"]));
    if phase == "all" {
        return phases.values().flatten().cloned().collect();
    }
    phases.remove(phase).unwrap_or_default()
}

pub fn phase_names() -> &'static [&'static str] {
    &["p1", "p2", "p3", "p4", "p5", "p6", "p7", "all"]
}

/// Detection seam for measurement (d): the first sample that starts a
/// window whose time-pos slope is real speed within +-5 %. Samples are
/// (elapsed_ms_since_resume, time_pos). None when no such window exists.
pub fn real_speed_start_ms(samples: &[(f64, f64)]) -> Option<f64> {
    for (i, (ms_i, tp_i)) in samples.iter().copied().enumerate() {
        for &(ms_j, tp_j) in samples.iter().skip(i + 1) {
            let dt_ms = ms_j - ms_i;
            if dt_ms < 800.0 {
                continue;
            }
            if dt_ms > 1800.0 {
                break;
            }
            let slope = (tp_j - tp_i) / (dt_ms / 1000.0);
            if (0.95..=1.05).contains(&slope) {
                return Some(ms_i);
            }
            break;
        }
    }
    None
}

/// Runs a read-only command with a hidden console and captures UTF-8
/// stdout (chcp 65001 first: the OEM codepage would mangle non-ASCII).
fn run_readonly(prog: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(prog)
        .args(args)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

/// Runs a read-only command line through PowerShell and recodes its
/// console text (OEM codepage, GBK on this machine) to UTF-8 so the JSON
/// stays readable; non-zero child exit counts as a failure.
fn run_cmd_line(line: &str) -> Option<String> {
    let script = format!(
        "$x = ({line}) -join [Environment]::NewLine; \
         if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) {{ exit 1 }}; \
         [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         Write-Output $x"
    );
    run_readonly(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", &script],
    )
}

/// Windows power plan, read-only (powercfg query; nothing is set or
/// changed). Raw outputs land in JSON; absence carries a reason.
pub fn power_json(reasons: &mut std::collections::BTreeMap<String, String>) -> serde_json::Value {
    let mut out = serde_json::Map::new();
    for (key, line) in [
        ("activeScheme", "powercfg /getactivescheme"),
        (
            "monitorIdleAc",
            "powercfg /query SCHEME_CURRENT SUB_VIDEO VIDEOIDLE",
        ),
        (
            "standbyIdleAc",
            "powercfg /query SCHEME_CURRENT SUB_SLEEP STANDBYIDLE",
        ),
    ] {
        match run_cmd_line(line) {
            Some(text) => {
                let clipped: String = text.chars().take(1200).collect();
                out.insert(key.into(), serde_json::json!(clipped.trim().to_string()));
            }
            None => {
                reasons.insert(
                    format!("environment.power.{key}"),
                    "read-only powercfg query failed or returned non-zero".into(),
                );
                out.insert(key.into(), serde_json::Value::Null);
            }
        }
    }
    out.insert(
        "note".into(),
        serde_json::json!("read-only queries; no setting changed (hard rule)"),
    );
    serde_json::Value::Object(out)
}

/// GPU adapter facts via CIM (read-only). Utilization needs live counters
/// the probe does not sample: null with a reason.
pub fn gpu_json(reasons: &mut std::collections::BTreeMap<String, String>) -> serde_json::Value {
    let ps = "Get-CimInstance Win32_VideoController | Select-Object \
              Name,AdapterRAM,DriverVersion,CurrentHorizontalResolution, \
              CurrentVerticalResolution,Status | ConvertTo-Json -Compress";
    match run_cmd_line(ps) {
        Some(text) => match serde_json::from_str::<serde_json::Value>(text.trim()) {
            Ok(v) => v,
            Err(e) => {
                reasons.insert(
                    "environment.gpu".into(),
                    format!("CIM output was not JSON: {e}"),
                );
                serde_json::Value::Null
            }
        },
        None => {
            reasons.insert(
                "environment.gpu".into(),
                "read-only Get-CimInstance Win32_VideoController failed".into(),
            );
            serde_json::Value::Null
        }
    }
}

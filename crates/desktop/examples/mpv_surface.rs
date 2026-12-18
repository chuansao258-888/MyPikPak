#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! One-shot M8b libmpv prototype gate probe (§6.7.3.6, M8-R44..M8-R53).
//! Not shipped; lives only under examples/ and its module directory.
//!
//! Headless is the default mode; `--visible` may only be started by the
//! user on the desktop (M8-R4 / M8-R50).

#[path = "mpv_surface/barcode.rs"]
mod barcode;
#[path = "mpv_surface/child_surface.rs"]
mod child_surface;
#[path = "mpv_surface/digest.rs"]
mod digest;
#[path = "mpv_surface/events.rs"]
mod events;
#[path = "mpv_surface/ffi.rs"]
mod ffi;
#[path = "mpv_surface/headless.rs"]
mod headless;
#[path = "mpv_surface/manual.rs"]
mod manual;
#[path = "mpv_surface/metrics.rs"]
mod metrics;
#[path = "mpv_surface/player.rs"]
mod player;
#[path = "mpv_surface/release.rs"]
mod release;
#[path = "mpv_surface/report.rs"]
mod report;
#[path = "mpv_surface/resume.rs"]
mod resume;
#[path = "mpv_surface/resume_env.rs"]
mod resume_env;
#[path = "mpv_surface/sample.rs"]
mod sample;
#[path = "mpv_surface/seek.rs"]
mod seek;
#[path = "mpv_surface/smoke.rs"]
mod smoke;
#[path = "mpv_surface/state.rs"]
mod state;
#[path = "mpv_surface/surface.rs"]
mod surface;
#[path = "mpv_surface/visible.rs"]
mod visible;
#[path = "mpv_surface/window.rs"]
mod window;

use std::process::ExitCode;

use report::{Mode, ParsedArgs};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let parsed = match report::parse_args(args) {
        Ok(p) => p,
        Err(errors) => {
            eprintln!(
                "mpv_surface: argument error(s):\n{}\n\nusage:\n  \
                 mpv_surface --libmpv <abs dll> --samples <abs dir> [--headless] \
                 --probe-json <abs file> [--quick]\n  \
                 mpv_surface --visible --surface parent|child --libmpv <abs dll> \
                 --samples <abs dir> --manual-json <abs file>\n  \
                 mpv_surface --resume-probe [--resume-phase p1|p2|p3|p4|p5|p6|p7|all] \
                 --libmpv <abs dll> --samples <abs dir> --probe-json <abs file>",
                errors.join("\n")
            );
            return ExitCode::from(2);
        }
    };
    match parsed.mode {
        Mode::Headless => exit_for_headless(&parsed),
        Mode::ResumeProbe => match resume::run(&parsed) {
            Ok(true) => {
                eprintln!("mpv_surface resume-probe: window guard fired (M8-R52)");
                ExitCode::from(3)
            }
            Ok(false) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("mpv_surface resume-probe: {e}");
                ExitCode::from(1)
            }
        },
        Mode::Visible => match visible::run(&parsed, false) {
            Ok(code) => ExitCode::from(code.max(0) as u8),
            Err(e) => {
                eprintln!("mpv_surface visible: {e}");
                ExitCode::from(1)
            }
        },
        Mode::VisibleSmoke => match visible::run(&parsed, true) {
            Ok(code) => ExitCode::from(code.max(0) as u8),
            Err(e) => {
                eprintln!("mpv_surface visible-smoke: {e}");
                ExitCode::from(1)
            }
        },
    }
}

fn exit_for_headless(args: &ParsedArgs) -> ExitCode {
    let mut builder = report::ReportBuilder::new(report::run_id(), report::chrono_like_stamp());
    let outcome = headless::run(args, &mut builder);
    let guard_fired = builder
        .gate
        .get("windowGuard")
        .and_then(|g| g["fired"].as_bool())
        .unwrap_or(false);
    let written = report::finish(&mut builder, out_path(args));
    match (outcome, written) {
        (Ok(()), Ok(_)) => ExitCode::SUCCESS,
        (_, Err(e)) => {
            eprintln!("mpv_surface: could not write report: {e}");
            ExitCode::from(1)
        }
        (Err(e), Ok(_)) => {
            eprintln!("mpv_surface: probe aborted: {e}");
            if guard_fired {
                ExitCode::from(3) // M8-R52 hard protection fired
            } else {
                ExitCode::from(1)
            }
        }
    }
}

fn out_path(args: &ParsedArgs) -> &std::path::Path {
    args.probe_json
        .as_deref()
        .expect("parse_args requires --probe-json for headless")
}

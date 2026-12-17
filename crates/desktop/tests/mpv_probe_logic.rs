#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! Pure-logic verification for the M8b probe modules. These run in
//! `cargo test --workspace` without libmpv: every native seam is a fake
//! table (TEST-01) and no window is created (M8-R4). Tests live in
//! `mpv_probe/` topic files (MPV-05); this root wires the modules.
//!
//! The `allow(dead_code)` covers items that exist for the example binary
//! (main.rs is not included here) — it is not used to hide dead probe code.

#![cfg(windows)]
#![allow(dead_code)]

#[path = "../examples/mpv_surface/barcode.rs"]
mod barcode;
#[path = "../examples/mpv_surface/child_surface.rs"]
mod child_surface;
#[path = "../examples/mpv_surface/digest.rs"]
mod digest;
#[path = "../examples/mpv_surface/events.rs"]
mod events;
#[path = "../examples/mpv_surface/ffi.rs"]
mod ffi;
#[path = "../examples/mpv_surface/headless.rs"]
mod headless;
#[path = "../examples/mpv_surface/manual.rs"]
mod manual;
#[path = "../examples/mpv_surface/metrics.rs"]
mod metrics;
#[path = "../examples/mpv_surface/player.rs"]
mod player;
#[path = "../examples/mpv_surface/release.rs"]
mod release;
#[path = "../examples/mpv_surface/report.rs"]
mod report;
#[path = "../examples/mpv_surface/resume.rs"]
mod resume;
#[path = "../examples/mpv_surface/resume_env.rs"]
mod resume_env;
#[path = "../examples/mpv_surface/sample.rs"]
mod sample;
#[path = "../examples/mpv_surface/seek.rs"]
mod seek;
#[path = "../examples/mpv_surface/smoke.rs"]
mod smoke;
#[path = "../examples/mpv_surface/state.rs"]
mod state;
#[path = "../examples/mpv_surface/surface.rs"]
mod surface;
#[path = "../examples/mpv_surface/visible.rs"]
mod visible;
#[path = "../examples/mpv_surface/window.rs"]
mod window;

#[path = "mpv_probe/support.rs"]
pub mod support;
#[path = "mpv_probe/t_barcode.rs"]
mod t_barcode;
#[path = "mpv_probe/t_guard.rs"]
mod t_guard;
#[path = "mpv_probe/t_loader.rs"]
mod t_loader;
#[path = "mpv_probe/t_player.rs"]
mod t_player;
#[path = "mpv_probe/t_resume.rs"]
mod t_resume;
#[path = "mpv_probe/t_visible.rs"]
mod t_visible;

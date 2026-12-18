#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[allow(unused)]
#[path = "ipc_common/mod.rs"]
mod ipc_common;

#[allow(unused)]
#[path = "playback_wiring/kit.rs"]
mod kit;

#[path = "mpv_native/waiting.rs"]
mod waiting;

#[path = "mpv_native/fake_track_node.rs"]
mod fake_track_node;

#[path = "mpv_native/fake_ffi.rs"]
mod fake_ffi;

#[path = "mpv_native/loader_and_static.rs"]
mod loader_and_static;

#[path = "mpv_native/wid_surface.rs"]
mod wid_surface;

#[path = "mpv_native/controller_ops.rs"]
mod controller_ops;

#[path = "mpv_native/lifecycle_and_events.rs"]
mod lifecycle_and_events;

#[path = "mpv_native/window_and_wiring.rs"]
mod window_and_wiring;

#[path = "mpv_native/swap_and_pump.rs"]
mod swap_and_pump;

#[path = "mpv_native/reveal.rs"]
mod reveal;

#[path = "mpv_native/pump.rs"]
mod pump;

#[path = "mpv_native/review2.rs"]
mod review2;

#[path = "mpv_native/review2_duration.rs"]
mod review2_duration;

#[path = "mpv_native/review2_silence.rs"]
mod review2_silence;

#[path = "mpv_native/review3_core.rs"]
mod review3_core;

#[path = "mpv_native/review3_ctrl.rs"]
mod review3_ctrl;

#[path = "mpv_native/review3_order.rs"]
mod review3_order;

#[path = "mpv_native/retirement.rs"]
mod retirement;

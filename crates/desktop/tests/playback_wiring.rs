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

#[path = "playback_wiring/kit.rs"]
mod kit;

#[path = "playback_wiring/open_and_bootstrap.rs"]
mod open_and_bootstrap;

#[path = "playback_wiring/close_and_session.rs"]
mod close_and_session;

#[path = "playback_wiring/channels.rs"]
mod channels;

#[path = "playback_wiring/host_actions.rs"]
mod host_actions;

#[path = "playback_wiring/window_fit_and_opener.rs"]
mod window_fit_and_opener;

#[path = "playback_wiring/history_and_safety.rs"]
mod history_and_safety;

#[path = "playback_wiring/history_delete.rs"]
mod history_delete;

#[path = "playback_wiring/development_assembly.rs"]
mod development_assembly;

#[path = "playback_wiring/vwr_b17a.rs"]
mod vwr_b17a;

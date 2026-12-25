#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "support/mod.rs"]
mod support;

#[path = "pikpak_wiring/kit.rs"]
mod kit;

#[path = "pikpak_wiring/gate_and_dispatch.rs"]
mod gate_and_dispatch;

#[path = "pikpak_wiring/production_and_static.rs"]
mod production_and_static;

#[path = "pikpak_wiring/background_and_ports.rs"]
mod background_and_ports;

#[path = "pikpak_wiring/real_assembly.rs"]
mod real_assembly;

#[path = "pikpak_wiring/viewer_categories.rs"]
mod viewer_categories;

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! Startup request-gating suite: while the session is Restoring, no authenticated
//! traffic may reach the transport. Shared ScriptedHttp/assembly harness lives in
//! `optimistic_startup/kit.rs`; scenarios are grouped by responsibility.

#[path = "optimistic_startup/kit.rs"]
mod kit;

#[path = "optimistic_startup/gated_families.rs"]
mod gated_families;

#[path = "optimistic_startup/retry_and_pollers.rs"]
mod retry_and_pollers;

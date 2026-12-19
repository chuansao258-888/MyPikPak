#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "share_common/mod.rs"]
mod share_common;

#[path = "share_lifecycle/cache.rs"]
mod cache;
#[path = "share_lifecycle/clipboard.rs"]
mod clipboard;
#[path = "share_lifecycle/create.rs"]
mod create;
#[path = "share_lifecycle/listing.rs"]
mod listing;
#[path = "share_lifecycle/reconcile.rs"]
mod reconcile;
#[path = "share_lifecycle/revoke.rs"]
mod revoke;
#[path = "share_lifecycle/save.rs"]
mod save;
#[path = "share_lifecycle/session.rs"]
mod session;

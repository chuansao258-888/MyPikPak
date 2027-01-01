#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "trash_common/mod.rs"]
mod trash_common;

#[path = "trash_lifecycle/changes.rs"]
mod changes;
#[path = "trash_lifecycle/confirmation.rs"]
mod confirmation;
#[path = "trash_lifecycle/listing.rs"]
mod listing;
#[path = "trash_lifecycle/reconcile.rs"]
mod reconcile;

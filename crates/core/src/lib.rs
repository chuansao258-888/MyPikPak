#![cfg_attr(
    test,
    allow(
        clippy::disallowed_methods,
        clippy::disallowed_macros,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic
    )
)]
#![doc = "Core services, ports and domain-rule implementations."]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented
    )
)]
#![doc = "Core layer: services, ports and shared backend policies."]

pub mod account;
pub mod capability;
pub mod clipboard;
pub mod cloud;
pub mod collections;
pub mod desktop_policy;
pub mod drive;
pub mod duplicates;
pub mod ledger;
pub mod library;
pub(crate) mod limits;
pub mod playback;
pub mod retry;
pub mod search;
pub mod session;
pub mod settings;
pub mod share;
pub(crate) mod shared;
pub use shared::bounded_ring;
pub use shared::page_snapshot;
pub mod sync;
pub mod tasks;
pub mod thumbnails;
pub mod transfers;
pub mod trash;

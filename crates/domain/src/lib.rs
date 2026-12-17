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
pub mod account;
pub mod capability;
/// Cloud task, archive extraction values and transient secrets.
pub mod cloud;
pub mod collections;
pub mod drive;
pub mod drive_sort;
pub mod duplicates;
pub mod error;
pub mod http;
pub mod ids;
pub mod library;
pub mod limits;
pub mod playback;
pub mod retry;
pub mod search;
pub mod session;
pub mod settings;
/// In-memory share values and external preview outcomes.
pub mod share;
pub mod time;
pub mod transfers;
pub mod trash;

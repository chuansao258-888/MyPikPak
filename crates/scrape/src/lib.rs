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
pub mod dmm;
pub mod dmm_cover;
mod dom;
pub mod http;
pub mod javdb;
pub mod official_cover;
pub mod subtitle;
pub mod uncensored;
pub mod whatslink;

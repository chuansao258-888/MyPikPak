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
#![doc = "Offline provider: deterministic synthetic ports for development and tests."]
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
pub mod auth;
pub mod cloud;
pub mod drive;
pub mod library;
pub mod limits;
pub use library::FakeScrapeSource;
pub mod photos;
pub mod playback;
mod rows;
pub mod search;
pub mod settings;
pub mod share;
#[cfg(test)]
mod tests;
pub mod transfers;
pub mod trash;

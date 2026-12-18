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
pub mod account;
pub mod auth;
pub mod cloud;
pub mod drive;
pub mod library;
pub use library::FakeScrapeSource;
pub mod playback;
pub mod search;
pub mod settings;
pub mod share;
pub mod transfers;
pub mod trash;

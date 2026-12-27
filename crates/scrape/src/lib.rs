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
#![doc = "Scrape sources, cover/subtitle lookup and status mapping."]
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
#![doc = "Scrape layer: source clients and local result contracts."]
pub mod dmm;
pub mod dmm_cover;
mod dom;
pub mod http;
mod image_decode;
pub mod javdb;
pub mod javlibrary;
pub mod maker;
pub mod official_cover;
pub mod photos;
pub mod subtitle;
pub mod uncensored;
pub mod whatslink;

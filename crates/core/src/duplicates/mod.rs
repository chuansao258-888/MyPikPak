//! Exact duplicate discovery and online verification.

pub mod ports;
mod service;

pub use ports::DuplicatesStore;
pub use service::{DuplicateVerification, DuplicatesService};

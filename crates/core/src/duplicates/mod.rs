//! Exact duplicate discovery and online verification.

pub mod ports;
mod rules;
mod service;

pub use ports::{CancelFlag, DuplicateRulesStore, DuplicatesStore};
pub use rules::{decode_keep_rules, encode_keep_rules, validate_keep_rules};
pub use service::{DuplicateVerification, DuplicatesService};

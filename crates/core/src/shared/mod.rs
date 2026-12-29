//! Shared non-capability utilities importable by every core area (CA-1).

pub mod bounded_ring;
pub(crate) mod clock;
pub(crate) mod cursor_chain;
pub mod ids;
pub mod page_snapshot;
pub mod qos;
pub mod retry;
pub mod store_call;
pub mod sync;
pub mod tasks;
pub mod terminal;
pub(crate) mod write_ledger;

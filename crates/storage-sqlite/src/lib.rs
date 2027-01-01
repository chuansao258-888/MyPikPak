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
#![doc = "SQLite storage: migrations, writer queue, read pool and store lanes."]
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
#![doc = "Storage layer: SQLite migrations, reader pool and single writer."]
pub mod migrations;
mod store;

pub use store::SqliteTransferStore;
pub use store::{
    BootPreferences, StoreLane, entries_named_sql, monotonic_now, read_boot_preferences,
    read_boot_proxy, read_boot_render_flags,
};

/// Takes and returns all buffered writer-watch diagnostic lines.
pub fn drain_writer_watch() -> Vec<String> {
    store::writer_watch::drain()
}

pub(crate) fn transfers_storage_failed() -> mypikpak_core::transfers::ports::StorageError {
    mypikpak_core::transfers::ports::StorageError::Failed
}

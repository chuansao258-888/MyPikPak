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
pub mod migrations;
mod store;

pub use store::SqliteTransferStore;
pub use store::{
    BootPreferences, StoreLane, read_boot_preferences, read_boot_proxy, read_boot_render_flags,
};

pub(crate) fn transfers_storage_failed() -> mypikpak_core::transfers::ports::StorageError {
    mypikpak_core::transfers::ports::StorageError::Failed
}

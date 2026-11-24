//! Trash listing, restore, purge and scope-epoch confirmation orchestration.

mod cursors;
mod ledger;
mod listing;
mod move_to_trash;
mod ports;
mod purge;
mod restore;
mod service;
mod views;

pub use ports::{TokenSource, TrashFuture, TrashRemote};
pub use service::TrashService;
pub use views::{
    DeleteOutcome, EmptyResult, TRASH_BATCH_MAX, TRASH_EMPTY_OPERATION, TRASH_LIST_OPERATION,
    TRASH_PURGE_OPERATION, TRASH_REMOVE_OPERATION, TRASH_RESTORE_OPERATION, TrashListOutcome,
};

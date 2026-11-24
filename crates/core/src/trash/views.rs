//! Operation names and public outcomes of the trash module.

use mypikpak_domain::{
    drive::BatchItemResult,
    trash::{TrashPage, TrashScope},
};

pub const TRASH_REMOVE_OPERATION: &str = "trash.entry.remove";
pub const TRASH_LIST_OPERATION: &str = "trash.list";
pub const TRASH_RESTORE_OPERATION: &str = "trash.entry.restore";
pub const TRASH_PURGE_OPERATION: &str = "trash.entry.purge";
pub const TRASH_EMPTY_OPERATION: &str = "trash.empty";

pub const TRASH_BATCH_MAX: usize = 128;
pub(in crate::trash) const DISCOVERY_MAX_PAGES: usize = 64;
pub(in crate::trash) const DISCOVERY_MAX_ITEMS: usize = 100_000;
pub(in crate::trash) const MAX_TOKENS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashListOutcome {
    pub page: TrashPage,
    pub scope: TrashScope,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteOutcome {
    pub results: Vec<BatchItemResult>,
    pub new_scope_epoch: u64,
    pub remaining_total_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptyResult {
    pub deleted_total_count: u64,
    pub new_scope_epoch: u64,
}

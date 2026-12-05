pub mod incremental;
pub mod ports;
pub mod repair;

mod builder;
mod builder_catchup;
mod builder_pass;
mod cache_bytes;
mod drive_changes;
mod facet_page;
mod fold;
mod history;
mod local_cursor;
mod local_detail;
mod local_drive;
mod local_facet;
mod local_folder;
mod query;
mod recent_snapshot;
mod service;
mod siblings;

pub use drive_changes::DriveChange;
pub use fold::{escape_like_pattern, fold_name};
pub use incremental::{ObservedDriveRemote, ObservedTrashRemote};
pub use local_folder::FolderPreviewItem;
pub use ports::{
    ActiveGeneration, AllPage, ChildPage, FacetPageRequest, FacetPageRows, FolderCoverage,
    GenerationRecord, GenerationState, IndexPatch, IndexStatusRecord, IndexedChild, IndexedEntry,
    IndexedRow, LEGACY_EPOCH_THRESHOLD_MS, ListedEntry, PatchOutcome, SearchClock, SearchFuture,
    SearchIndexSource, SearchIndexStore, SearchRemote, SiblingNames, is_known_epoch_ms,
};
pub use service::SearchService;

pub const QUERY_OPERATION: &str = "search.query";

/// Registered bounded constants (M7-D01/D03 `实施前核验`, SIMP-02: each bound
/// keeps one build pass finite and one page small).
pub const SEARCH_PAGE_SIZE: u64 = 50;
pub const SEARCH_HISTORY_LIMIT: usize = 20;
pub const LIST_ALL_PAGE_SIZE: usize = 500;
pub const INDEX_ENTRY_LIMIT: u64 = 5_000_000;
pub const INDEX_DIRECTORY_LIMIT: u64 = 1_000;
/// Full rebuild interval (L4, M7-R2/R3): 3 days in milliseconds.
pub const FULL_REBUILD_AFTER_MS: i64 = 3 * 24 * 60 * 60 * 1000;
pub const L3_THROTTLE_MS: i64 = 1_000;
pub const FOCUS_L3_THROTTLE_MS: i64 = L3_THROTTLE_MS;
pub const L3_RETRY_DELAY_MS: u32 = 2_000;
pub const L3_MAX_RETRIES: u8 = 10;

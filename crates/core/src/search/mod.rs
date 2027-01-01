pub mod incremental;
pub mod ports;
pub mod repair;

mod builder;
mod cache_bytes;
mod drive_changes;
mod facet_page;
mod find;
mod fold;
mod history;
mod local;
mod query;
mod recent_snapshot;
mod service;
mod siblings;

pub use drive_changes::DriveChange;
pub(in crate::search) use drive_changes::merge_drive_changes;
pub use fold::{escape_like_pattern, fold_name, keyword_variants};
pub use incremental::{ObservedDriveRemote, ObservedTrashRemote};
pub use local::FolderPreviewItem;
pub use ports::{
    ActiveGeneration, AllPage, ChildPage, FacetPageRequest, FacetPageRows, FindHits, FindQuery,
    FindSortOrder, FolderCoverage, GenerationRecord, GenerationState, IndexChangeObserver,
    IndexPatch, IndexStatusRecord, IndexedChild, IndexedEntry, IndexedRow,
    LEGACY_EPOCH_THRESHOLD_MS, ListedEntry, NameCheckItem, NameCheckResult, NamesTakenResult,
    PatchOutcome, SearchClock, SearchFuture, SearchIndexSource, SearchIndexStore, SearchRemote,
    SiblingNames, is_known_epoch_ms,
};
pub use query::sort_key_to_drive_entry;
pub use service::SearchService;

pub const QUERY_OPERATION: &str = "search.query";

pub use crate::limits::SEARCH_HISTORY_LIMIT;
/// Registered bounded constants (M7-D01/D03 `实施前核验`, SIMP-02: each bound
/// keeps one build pass finite and one page small).
pub use crate::limits::SEARCH_PAGE_SIZE;
pub const LIST_ALL_PAGE_SIZE: usize = mypikpak_domain::limits::API_PAGE_SCAN_ITEMS as usize;
/// Full rebuild interval (L4, M7-R2/R3): 3 days in milliseconds.
pub use crate::limits::FULL_REBUILD_AFTER_MS;
pub use crate::limits::INDEX_DIRECTORY_LIMIT;
pub use crate::limits::INDEX_ENTRY_LIMIT;
pub use crate::limits::L3_THROTTLE_MS;
pub const FOCUS_L3_THROTTLE_MS: i64 = L3_THROTTLE_MS;
pub use crate::limits::L3_MAX_RETRIES;
pub use crate::limits::L3_RETRY_DELAY_MS;
/// PR-9: max patches per `apply_changes_with_sync` call within an L3 per-page
/// apply, bounding how long the mutation gate is held for one page chunk.
pub const L3_APPLY_CHUNK: usize = mypikpak_domain::limits::API_PAGE_SCAN_ITEMS as usize;
/// PR-3: minimum monotonic spacing between an L3 run's cache/mutation
/// invalidation and drive-change publishes (they coalesce within one run).
pub use crate::limits::L3_SIDE_EFFECT_COALESCE_MS;

/// D9c (S9): fold a page's `sync_time` into the running watermark, defined as the
/// page whose instant (per `mypikpak_domain::time::parse_rfc3339_utc_ms`) is
/// greatest, keeping the original string of that maximum. Strings are never
/// compared (offsets differ); a page without a parseable `sync_time` never
/// lowers or clears the tracked value. `best` is `(instant_ms, original_string)`.
pub(in crate::search) fn track_max_sync_time(
    best: &mut Option<(i64, String)>,
    candidate: Option<&str>,
) {
    let Some(candidate) = candidate else {
        return;
    };
    let Some(ms) = mypikpak_domain::time::parse_rfc3339_utc_ms(Some(candidate)) else {
        return;
    };
    let replace = match best.as_ref() {
        Some((cur_ms, _)) => ms > *cur_ms,
        None => true,
    };
    if replace {
        *best = Some((ms, candidate.to_owned()));
    }
}

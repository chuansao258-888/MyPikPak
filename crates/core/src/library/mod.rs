pub const LIBRARY_REQUEST_PREFIX: &str = "lib:";
pub const LIBRARY_SUBTITLE_REQUEST_PREFIX: &str = "lib:sub:";
mod jobs;
pub mod scrape;
mod terminal;
pub use crate::limits::{
    LIBRARY_IDLE_KEEP_MS, LIBRARY_ORGANIZE_MAX_PICKED, LIBRARY_ORGANIZE_PAGE_MAX,
    LIBRARY_ROOT_BATCH_MAX, LIBRARY_SCRAPE_JOB_MAX_FOLDERS, LIBRARY_SCRAPE_MAX_FOLDERS,
    LIBRARY_TAG_WORKS_MAX, SCRAPE_ACTOR_PHOTO_SEARCH_MAX_CHARS, SCRAPE_API_THROTTLE_SPACING_MS,
    SCRAPE_CDN_THROTTLE_SPACING_MS, SCRAPE_COVER_PROBE_BUDGET_MS, SCRAPE_DMM_FALLBACK_PROBES,
    SCRAPE_ITEM_BUDGET_MS,
};
pub use jobs::{
    PreviewQueue, ScrapeDetail, ScrapeJobEvent, ScrapeJobStart, ScrapeOwner, ScrapePlacement,
    ScrapeResultsPage, ScrapeStage, ScrapeStageEvent, ScrapeStatus,
};
pub(crate) mod code;
pub mod cover;
mod discover;
pub mod merge;
pub mod nfo;
pub mod nfo_read;
pub mod organize;
pub mod photos;
pub mod ports;
mod service;
pub mod subtitle;
mod sync_queue;
pub mod tag_names;
mod tags;
pub mod write;
use unicode_normalization::UnicodeNormalization;

/// Fold facet search text exactly like the indexed `folded_name` values.
pub fn fold_facet_query(value: &str) -> String {
    value
        .nfkc()
        .flat_map(char::to_lowercase)
        .filter(|character| !character.is_whitespace())
        .collect()
}

pub use code::{
    CodeKind, D2PassVariant, ExtractedCode, WorkCode, WorkVideo, classify, code_kind_for,
    extract_code, extract_work_code, folder_code, normalize_bare_code, work_code,
};
pub use discover::{DiscoveryDiff, discovery_diff, parent_refresh};
pub use ports::{LibraryStore, SyncStats, WorksPage};
pub use service::LibraryService;
pub use sync_queue::{LibrarySyncQueue, SyncNotifier};
pub use terminal::TerminalReports;

use std::{future::Future, pin::Pin};

use mypikpak_domain::{
    drive::{
        DriveEntry, DriveFacet, EntryCategory, EntryId, EntryKind, FilterCategory, SortDirection,
        SortField,
    },
    error::DomainError,
    search::SearchCoverage,
};

pub type SearchFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;

/// One child of an enumerated directory. `shared`/`uploaded` are only set
/// when the source has facts for them (M7-D01); the schema default is false.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedChild {
    pub entry: DriveEntry,
    pub created_at: Option<String>,
    pub shared: bool,
    pub uploaded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildPage {
    pub items: Vec<IndexedChild>,
    pub next_cursor: Option<String>,
}

/// One entry returned by full-drive (`list_all`, API-I1) or incremental
/// (`list_changes_since`, DRV-03) enumeration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedEntry {
    pub entry: DriveEntry,
    pub parent_id: Option<EntryId>,
    pub created_at: Option<String>,
    pub shared: bool,
    pub uploaded: bool,
    pub trashed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllPage {
    pub items: Vec<ListedEntry>,
    pub next_token: Option<String>,
    pub sync_time: Option<String>,
    pub skipped_entries: u64,
}

/// One incremental mutation applied to the active generation (and replayed onto
/// a building generation at activation so double-write never loses updates).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexPatch {
    Upsert(IndexedEntry),
    Delete(String),
    Rename {
        entry_id: String,
        display_name: String,
        folded_name: String,
        modified_at_ms: Option<i64>,
    },
    SetStarred {
        entry_id: String,
        starred: bool,
    },
    SetCreatedAt {
        entry_id: String,
        created_at_ms: i64,
    },
    Move {
        entry_id: String,
        parent_id: Option<String>,
        display_name: Option<String>,
        folded_name: Option<String>,
    },
    ReconcileParent {
        parent_id: Option<String>,
        entries: Vec<IndexedEntry>,
    },
}

/// Summary returned by `apply_active_patches` / `apply_changes` so L2 can
/// trigger L3 only when a reconcile actually removed rows (M7A-IR-19).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PatchOutcome {
    pub applied: bool,
    pub removed_rows: usize,
}

/// Lightweight hook for derived local indexes. Implementations enqueue work;
/// callers never wait for the observer to recompute its projection.
pub trait IndexChangeObserver: Send + Sync {
    fn generation_activated(&self, account: &str);
    fn patches_applied(&self, account: &str, parent_ids: &[String]);
}

/// One directory snapshot row for the generation under construction. Only
/// visible metadata is stored: no local paths, URLs or credentials (SEC-01).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedEntry {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub entry_id: String,
    pub parent_id: Option<String>,
    pub display_name: String,
    pub folded_name: String,
    pub entry_kind: EntryKind,
    pub category: EntryCategory,
    pub size_bytes: Option<u64>,
    pub content_hash: Option<String>,
    /// Epoch milliseconds; `None` sorts as oldest.
    pub modified_at_ms: Option<i64>,
    /// Epoch milliseconds from DRV-01/02/03 `created_time`.
    pub created_at_ms: Option<i64>,
    pub starred: bool,
    /// `None` means unknown (e.g. L1/L2); upserts preserve existing stored
    /// values when `None` and default to `false` on insert (M7A-IR-11).
    pub shared: Option<bool>,
    pub uploaded: Option<bool>,
}

/// A query result row read back from the active generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedRow {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub entry_id: String,
    pub parent_id: Option<String>,
    pub display_name: String,
    pub folded_name: String,
    pub entry_kind: EntryKind,
    pub category: EntryCategory,
    pub size_bytes: Option<u64>,
    pub content_hash: Option<String>,
    pub modified_at_ms: Option<i64>,
    pub created_at_ms: Option<i64>,
    pub starred: bool,
    pub location_label: String,
    pub ancestor_ids: Vec<String>,
}

/// BRN-05: the indexed parent and the names of the other children of that
/// parent for one entry. `sibling_names` never includes the entry itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiblingNames {
    pub entry_id: String,
    pub parent_id: Option<String>,
    pub sibling_names: Vec<String>,
}

/// NAM-2: one name to check in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameCheckItem {
    pub name: String,
    pub kind: EntryKind,
}

/// NAM-2: lookup answer for one item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameCheckResult {
    pub taken: bool,
    pub taken_by: Option<String>,
    pub suggested_name: Option<String>,
}

/// NAM-2: the checked folder plus one answer per requested item, same order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamesTakenResult {
    pub parent_id: Option<String>,
    pub items: Vec<NameCheckResult>,
}

/// BRW-B17: one local facet page computed entirely in storage. `expected_generation`
/// fences a continuation to the generation page 1 observed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FacetPageRequest {
    pub facet: DriveFacet,
    pub created_after_ms: Option<i64>,
    pub filter_category: FilterCategory,
    pub sort_field: SortField,
    pub sort_direction: SortDirection,
    pub offset: usize,
    pub limit: usize,
    pub expected_generation: Option<i64>,
}

/// Rows for one requested page plus whether another page exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FacetPageRows {
    pub rows: Vec<IndexedRow>,
    pub has_more: bool,
    pub generation: Option<i64>,
}

pub use crate::limits::LEGACY_EPOCH_THRESHOLD_MS;

/// Returns `true` when `ts_ms` is a wall-clock UTC epoch millisecond timestamp
/// (`>= 10^12`); smaller values are legacy monotonic/test timestamps ("unknown").
pub fn is_known_epoch_ms(ts_ms: i64) -> bool {
    ts_ms >= LEGACY_EPOCH_THRESHOLD_MS
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FolderCoverage {
    pub complete: bool,
    pub last_reconciled_at_ms: Option<i64>,
}

impl FolderCoverage {
    /// Returns `true` when `last_reconciled_at_ms` is missing or a legacy
    /// non-epoch timestamp (`< 10^12`).
    pub fn is_stale(&self) -> bool {
        !self.last_reconciled_at_ms.is_some_and(is_known_epoch_ms)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveGeneration {
    pub generation: i64,
    pub coverage: SearchCoverage,
    pub scanned_directories: u64,
    pub indexed_entries: u64,
    pub sync_time: Option<String>,
    pub last_full_build_at_ms: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerationState {
    Building,
    Active,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenerationRecord {
    pub generation: i64,
    pub state: GenerationState,
    pub coverage: SearchCoverage,
    pub scanned_directories: u64,
    pub indexed_entries: u64,
    pub error_code: Option<String>,
    pub sync_time: Option<String>,
    pub resume_page_token: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexStatusRecord {
    /// The `active` generation of the account, when one exists.
    pub active: Option<ActiveGeneration>,
    /// The newest generation row (building/failed/active), when any exists.
    pub latest: Option<GenerationRecord>,
}

/// Sort order for CLI `find` scans over the local index (CLI-R17).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FindSortOrder {
    Size,
    Date,
    #[default]
    Name,
}

/// Filter criteria for CLI `find` (CLI-R17, Ruling 3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FindQuery {
    pub folder_id: Option<String>,
    pub folded_name: Option<String>,
    pub filter: Option<mypikpak_domain::search::SearchFilter>,
    pub min_size_bytes: Option<u64>,
    pub max_size_bytes: Option<u64>,
    pub older_than_ms: Option<i64>,
    pub newer_than_ms: Option<i64>,
    pub sort: FindSortOrder,
    pub limit: usize,
}

/// Ordered entry ids from `find_ids`; rows are fetched in batches (B6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindHits {
    pub entry_ids: Vec<String>,
    pub more: bool,
}

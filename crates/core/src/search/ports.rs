use std::{future::Future, pin::Pin};

use mypikpak_domain::{
    drive::{
        DriveEntry, DriveFacet, DriveFacetQuery, EntryCategory, EntryId, EntryKind, FilterCategory,
        FolderStats, SortDirection, SortField,
    },
    error::DomainError,
    search::{SearchCoverage, SearchFilter, SearchSortKey, SearchSortSpec},
    session::AccountScope,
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
}

/// BRN-05: the indexed parent and the names of the other children of that
/// parent for one entry. `sibling_names` never includes the entry itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiblingNames {
    pub entry_id: String,
    pub parent_id: Option<String>,
    pub sibling_names: Vec<String>,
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

pub const LEGACY_EPOCH_THRESHOLD_MS: i64 = 1_000_000_000_000;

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

/// Directory enumeration seam for the index builder (fake or future real adapter).
pub trait SearchIndexSource: Send + Sync {
    fn list_children<'a>(
        &'a self,
        scope: &'a AccountScope,
        parent: Option<&'a EntryId>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage>;

    /// Full-drive paginated enumeration (`parent_id=*`, page size 500, API-I1).
    /// Builder tries this first and falls back to `list_children` only when
    /// this returns `DomainError::UnsupportedCapability`.
    fn list_all<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    /// Incremental change feed since `sync_time` (`modified_time > sync_time`,
    /// DRV-03 / API-I12). Defaults to unsupported.
    fn list_changes_since<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _sync_time: &'a str,
        _page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    /// Whether the source distinguishes shared/uploaded facts; when false the
    /// matching chips are not offered (M7-D01).
    fn supports_shared(&self) -> bool {
        false
    }

    fn supports_uploaded(&self) -> bool {
        false
    }
}

/// Synchronous generation/history storage owned by `storage-sqlite`.
pub trait SearchIndexStore: Send + Sync {
    /// Newest usable generation for the account, if any.
    fn status(&self, account: &str) -> Result<IndexStatusRecord, DomainError>;

    /// Clears `failed` rows and opens `MAX(generation)+1` as `building`.
    fn begin_generation(&self, account: &str, started_at_ms: i64) -> Result<i64, DomainError>;

    fn insert_batch(
        &self,
        account: &str,
        generation: i64,
        entries: &[IndexedEntry],
    ) -> Result<(), DomainError>;

    /// STU-B01/B06: persist the last first page of a facet for this account
    /// scope and query. Implementations may treat this as a cache.
    fn save_facet_page_snapshot(
        &self,
        _account: &str,
        _query: &DriveFacetQuery,
        _entries: &[DriveEntry],
    ) -> Result<(), DomainError> {
        Ok(())
    }

    /// The persisted first page for this account scope and query, when one
    /// exists. Never crosses account scopes.
    fn load_facet_page_snapshot(
        &self,
        _account: &str,
        _query: &DriveFacetQuery,
    ) -> Result<Option<Vec<DriveEntry>>, DomainError> {
        Ok(None)
    }

    /// Commits one page of entries and persists the resumable DRV-02
    /// `page_token`, optional initial `sync_time`, and progress counters in
    /// the same short transaction (M7-R4).
    #[allow(clippy::too_many_arguments)]
    fn commit_build_page(
        &self,
        account: &str,
        generation: i64,
        entries: &[IndexedEntry],
        resume_page_token: Option<&str>,
        sync_time: Option<&str>,
        scanned_directories: u64,
        indexed_entries: u64,
    ) -> Result<(), DomainError> {
        let _ = (
            resume_page_token,
            sync_time,
            scanned_directories,
            indexed_entries,
        );
        self.insert_batch(account, generation, entries)
    }

    /// Single transaction: retire every other generation, activate this one.
    fn activate_generation(
        &self,
        account: &str,
        generation: i64,
        coverage: SearchCoverage,
        scanned_directories: u64,
        indexed_entries: u64,
        finished_at_ms: i64,
    ) -> Result<(), DomainError>;

    /// Single transaction: retire every other generation, replay buffered
    /// write-through patches onto `generation`, record watermark + full-build
    /// timestamp, and activate `generation` (M7-R3).
    #[allow(clippy::too_many_arguments)]
    fn activate_generation_with_sync(
        &self,
        account: &str,
        generation: i64,
        coverage: SearchCoverage,
        scanned_directories: u64,
        indexed_entries: u64,
        finished_at_ms: i64,
        _sync_time: Option<&str>,
        _last_full_build_at_ms: i64,
        _patches: &[IndexPatch],
    ) -> Result<(), DomainError> {
        self.activate_generation(
            account,
            generation,
            coverage,
            scanned_directories,
            indexed_entries,
            finished_at_ms,
        )
    }

    /// Applies incremental patches to the account's active generation and
    /// optionally advances `sync_time` in the same transaction (M7-R3).
    /// Returns `applied: false` when no active generation exists.
    fn apply_active_patches(
        &self,
        _account: &str,
        _patches: &[IndexPatch],
        _new_sync_time: Option<&str>,
    ) -> Result<PatchOutcome, DomainError> {
        Ok(PatchOutcome::default())
    }

    /// Drops the generation's rows and records the failure; the previous
    /// active generation keeps serving (M7-D01).
    fn fail_generation(
        &self,
        account: &str,
        generation: i64,
        error_code: &str,
        finished_at_ms: i64,
    ) -> Result<(), DomainError>;

    /// Searches over folded names, newest first; `folded_keyword` arrives
    /// already Unicode case-folded, `after` is the keyset cursor
    /// `(coalesced modified_at, entry_id)` of the previous page tail.
    fn query_page(
        &self,
        account: &str,
        generation: i64,
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError>;

    /// Queries across multiple generations in priority order (e.g.
    /// `[building, active]`), deduplicating by `entry_id` so earlier
    /// generations win (M7-R4).
    fn query_generations(
        &self,
        account: &str,
        generations: &[i64],
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        let Some(&first) = generations.first() else {
            return Ok(Vec::new());
        };
        self.query_page(account, first, folded_keyword, filter, after, limit)
    }

    /// Queries across generations ordered by `sort` when the candidate set is
    /// bounded; returns `(rows, sort_applied)`.
    #[allow(clippy::too_many_arguments)]
    fn query_generations_sorted(
        &self,
        account: &str,
        generations: &[i64],
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        sort: SearchSortSpec,
        after: Option<&SearchSortKey>,
        limit: u64,
    ) -> Result<(Vec<IndexedRow>, bool), DomainError> {
        let sql_after = after.map(|key| (key.modified_at_ms.unwrap_or(-1), key.entry_id.as_str()));
        let rows = self.query_generations(
            account,
            generations,
            folded_keyword,
            filter,
            sql_after,
            limit,
        )?;
        Ok((rows, sort.is_sql_default()))
    }

    fn children(
        &self,
        _account: &str,
        _parent_id: Option<&str>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        Ok(Vec::new())
    }

    fn entry(&self, _account: &str, _entry_id: &str) -> Result<Option<IndexedRow>, DomainError> {
        Ok(None)
    }

    /// BRN-05: for each requested entry, its indexed parent and the names of
    /// the parent's other children (the entry itself excluded). Entries absent
    /// from the index are omitted from the result.
    fn sibling_names(
        &self,
        _account: &str,
        _entry_ids: &[String],
    ) -> Result<Vec<SiblingNames>, DomainError> {
        Ok(Vec::new())
    }

    /// Batched read of the given ids in the selected generation (BRW-B08a). Ids
    /// absent from the index are not returned; the caller keeps the order it
    /// asked for. Stores override this with one chunked statement.
    fn entries_by_ids(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<IndexedRow>, DomainError> {
        entry_ids
            .iter()
            .filter_map(|entry_id| self.entry(account, entry_id).transpose())
            .collect()
    }

    /// Computes recursive descendant stats (`folder_count`, `file_count`,
    /// `total_size_bytes`, `partial`) for `folder_id` in the selected
    /// generation using `idx_search_entries_parent`. Returns `Ok(None)` when
    /// the folder or active generation is absent from the local index.
    fn folder_stats(
        &self,
        _account: &str,
        _folder_id: &str,
        _max_rows: u64,
        _timeout_ms: u64,
    ) -> Result<Option<FolderStats>, DomainError> {
        Ok(None)
    }

    fn facet_entries(
        &self,
        _account: &str,
        _facet: DriveFacet,
        _created_after_ms: Option<i64>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        Ok(Vec::new())
    }

    /// True when [`Self::facet_page`] computes the facet filter, ordering and
    /// slice in storage. Stores that return false keep the Rust read/sort path.
    fn supports_facet_paging(&self) -> bool {
        false
    }

    /// BRW-B17: one bounded Recent/Starred page ordered exactly like
    /// `drive_sort::sort_entries(..., folders_first = true)`.
    fn facet_page(
        &self,
        _account: &str,
        _request: &FacetPageRequest,
    ) -> Result<FacetPageRows, DomainError> {
        Err(DomainError::UnsupportedCapability)
    }

    /// True only when the active generation was fully checked and every row
    /// has provider creation metadata. Existing pre-0009 generations default
    /// to false so Recent deliberately falls back to the remote facet.
    fn recent_created_at_complete(&self, _account: &str) -> Result<bool, DomainError> {
        Ok(false)
    }

    /// True when the active generation was built before migration 0008 added
    /// `created_at` (so missing `created_at` reflects schema age rather than
    /// upstream nulls).
    fn active_generation_predates_0008(&self, _account: &str) -> Result<bool, DomainError> {
        Ok(false)
    }

    /// One bounded, batched query for folder preview media. Each returned row
    /// is paired with its parent id and each parent contributes at most `limit`.
    fn preview_children(
        &self,
        _account: &str,
        _parent_ids: &[String],
        _limit: usize,
    ) -> Result<Vec<(String, IndexedRow)>, DomainError> {
        Ok(Vec::new())
    }

    fn folder_coverage(
        &self,
        _account: &str,
        _parent_id: Option<&str>,
    ) -> Result<FolderCoverage, DomainError> {
        Ok(FolderCoverage::default())
    }

    fn mark_folder_coverage(
        &self,
        _account: &str,
        _parent_id: Option<&str>,
        _complete: bool,
        _last_reconciled_at_ms: Option<i64>,
    ) -> Result<(), DomainError> {
        Ok(())
    }

    fn mark_generation_folder_coverage(
        &self,
        _account: &str,
        _generation: i64,
        _parent_id: Option<&str>,
        _complete: bool,
        _last_reconciled_at_ms: Option<i64>,
    ) -> Result<(), DomainError> {
        Ok(())
    }

    fn history_list(&self, account: &str, limit: usize) -> Result<Vec<(String, i64)>, DomainError>;

    fn history_record(
        &self,
        account: &str,
        folded_keyword: &str,
        keyword: &str,
        used_at_ms: i64,
    ) -> Result<(), DomainError>;

    fn history_remove(&self, account: &str, folded_keyword: &str) -> Result<(), DomainError>;

    fn history_clear(&self, account: &str) -> Result<(), DomainError>;

    /// Deletes all generations and entries for `account` only (M7b cache clear).
    fn clear_account(&self, _account: &str) -> Result<(), DomainError> {
        Ok(())
    }

    /// Reclaims free pages after an explicit cache clear (PERF-R4-S1-b).
    fn compact_after_clear(&self) -> Result<(), DomainError> {
        Ok(())
    }

    /// Returns the byte size of `account`'s cached index rows.
    fn cache_bytes(&self, _account: &str) -> Result<u64, DomainError> {
        Ok(0)
    }
}

/// Server-side search seam; injected only when `search.query` has evidence
/// (P01 gate, M7-D01). Never a silent fallback for local failures.
pub trait SearchRemote: Send + Sync {
    fn query_server_files<'a>(
        &'a self,
        account: &'a AccountScope,
        keyword: &'a str,
        filter: Option<SearchFilter>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, mypikpak_domain::search::SearchPage>;
}

/// Wall-clock UTC epoch millisecond seam for persisted timestamps and server
/// comparisons, plus a monotonic millisecond/sleep seam for in-process
/// throttles and retries (TEST-01).
pub trait SearchClock: Send + Sync {
    /// Wall-clock UTC epoch milliseconds.
    fn now_ms(&self) -> i64;

    /// Monotonic milliseconds for in-process durations/throttles.
    /// Defaults to `now_ms()` so deterministic fake clocks advance both.
    fn monotonic_ms(&self) -> i64 {
        self.now_ms()
    }

    fn sleep(&self, ms: u32) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            tokio::time::sleep(std::time::Duration::from_millis(u64::from(ms))).await;
        })
    }
}

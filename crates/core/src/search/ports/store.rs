use super::types::*;
use mypikpak_domain::{
    drive::{DriveEntry, DriveFacet, DriveFacetQuery, FolderStats},
    error::DomainError,
    search::{SearchCoverage, SearchFilter, SearchSortKey, SearchSortSpec},
};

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

    /// Exact matches in the selected index generation, capped at eleven.
    // reuse-ignore: port method behind SearchService::entries_named; names_taken is the sibling conflict check
    fn entries_named(
        &self,
        account: &str,
        parent_id: Option<&str>,
        name: &str,
    ) -> Result<Vec<IndexedRow>, DomainError>;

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

    /// NAM-2: exact-name lookups in one folder of the selected generation.
    /// With `rename_entry_id` the folder comes from that entry's index row and
    /// the entry itself is excluded; `parent_id` is then ignored. An absent
    /// entry or generation is an error.
    // reuse-ignore: port method behind SearchService::names_taken, same layering as sibling_names
    fn names_taken(
        &self,
        _account: &str,
        _parent_id: Option<&str>,
        _rename_entry_id: Option<&str>,
        _items: &[NameCheckItem],
    ) -> Result<NamesTakenResult, DomainError> {
        Err(DomainError::StorageFailed)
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

    /// CLI-R17 / Ruling 3 / B5 / B6: one pass over the account's active or
    /// building generation on the read pool, keeping only `(sort_key, entry_id)`.
    /// Returns `Ok(None)` when no index generation exists.
    fn find_ids(
        &self,
        _account: &str,
        _query: &FindQuery,
    ) -> Result<Option<FindHits>, DomainError> {
        Ok(None)
    }

    /// CLI-R17 / B6: fetches one chunk of `entry_ids` in caller order with
    /// location labels resolved.
    fn find_rows(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.entries_by_ids(account, entry_ids)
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

    /// Deletes `folded_keyword`'s row only while its `last_used_at` still
    /// equals `used_at_ms` (the record side fences M7-D01 with a post-write
    /// check instead of a state lock spanning I/O). The default keeps the
    /// unconditional semantics for stores without the timestamp guard.
    fn history_remove_if_used(
        &self,
        account: &str,
        folded_keyword: &str,
        _used_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.history_remove(account, folded_keyword)
    }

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

    /// FB-20 / W1219-PR-16: one-shot cleanup of scrape staging rows
    /// (`.*.mpk-*.tmp`) in one generation through the normal delete path so
    /// the FTS triggers stay consistent.
    fn purge_internal_staging(
        &self,
        _account: &str,
        _generation: i64,
    ) -> Result<usize, DomainError> {
        Ok(0)
    }
}

//! Single `SearchIndexStore` implementation for the store: a thin dispatcher
//! onto the concern modules beside it (a trait may only be implemented once).

use mypikpak_core::search::ports::{
    FacetPageRequest, FacetPageRows, FolderCoverage, IndexPatch, IndexStatusRecord, IndexedEntry,
    IndexedRow, NameCheckItem, NamesTakenResult, PatchOutcome, SearchIndexStore, SiblingNames,
};
use mypikpak_domain::{
    error::DomainError,
    search::{SearchCoverage, SearchFilter, SearchSortKey, SearchSortSpec},
};

use crate::store::SqliteTransferStore;

impl SearchIndexStore for SqliteTransferStore {
    // reuse-ignore: store impl of SearchIndexStore::entries_named
    fn entries_named(
        &self,
        account: &str,
        parent_id: Option<&str>,
        name: &str,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.store_entries_named(account, parent_id, name)
    }

    fn status(&self, account: &str) -> Result<IndexStatusRecord, DomainError> {
        self.store_status(account)
    }

    fn begin_generation(&self, account: &str, started_at_ms: i64) -> Result<i64, DomainError> {
        self.store_begin_generation(account, started_at_ms)
    }

    fn insert_batch(
        &self,
        account: &str,
        generation: i64,
        entries: &[IndexedEntry],
    ) -> Result<(), DomainError> {
        self.store_insert_batch(account, generation, entries)
    }

    fn save_facet_page_snapshot(
        &self,
        account: &str,
        query: &mypikpak_domain::drive::DriveFacetQuery,
        entries: &[mypikpak_domain::drive::DriveEntry],
    ) -> Result<(), DomainError> {
        self.store_save_facet_page_snapshot(account, query, entries)
    }

    fn load_facet_page_snapshot(
        &self,
        account: &str,
        query: &mypikpak_domain::drive::DriveFacetQuery,
    ) -> Result<Option<Vec<mypikpak_domain::drive::DriveEntry>>, DomainError> {
        self.store_load_facet_page_snapshot(account, query)
    }

    fn commit_build_page(
        &self,
        acct: &str,
        generation_id: i64,
        rows: &[IndexedEntry],
        token: Option<&str>,
        sync: Option<&str>,
        dirs: u64,
        count: u64,
    ) -> Result<(), DomainError> {
        self.store_commit_build_page(acct, generation_id, rows, token, sync, dirs, count)
    }

    fn activate_generation(
        &self,
        account: &str,
        generation: i64,
        coverage: SearchCoverage,
        scanned_directories: u64,
        indexed_entries: u64,
        finished_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.store_activate_generation(
            account,
            generation,
            coverage,
            scanned_directories,
            indexed_entries,
            finished_at_ms,
        )
    }

    fn activate_generation_with_sync(
        &self,
        account: &str,
        generation: i64,
        coverage: SearchCoverage,
        scanned_directories: u64,
        indexed_entries: u64,
        finished_at_ms: i64,
        sync_time: Option<&str>,
        last_full_build_at_ms: i64,
        patches: &[IndexPatch],
    ) -> Result<(), DomainError> {
        self.store_activate_generation_with_sync(
            account,
            generation,
            coverage,
            scanned_directories,
            indexed_entries,
            finished_at_ms,
            sync_time,
            Some(last_full_build_at_ms),
            patches,
        )
    }

    fn apply_active_patches(
        &self,
        account: &str,
        patches: &[IndexPatch],
        new_sync_time: Option<&str>,
    ) -> Result<PatchOutcome, DomainError> {
        self.store_apply_active_patches(account, patches, new_sync_time)
    }

    fn fail_generation(
        &self,
        account: &str,
        generation: i64,
        error_code: &str,
        finished_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.store_fail_generation(account, generation, error_code, finished_at_ms)
    }

    fn query_page(
        &self,
        account: &str,
        generation: i64,
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.store_query_page(account, generation, folded_keyword, filter, after, limit)
    }

    fn query_generations(
        &self,
        account: &str,
        generations: &[i64],
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.store_query_generations(account, generations, folded_keyword, filter, after, limit)
    }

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
        self.store_query_generations_sorted(
            account,
            generations,
            folded_keyword,
            filter,
            sort,
            after,
            limit,
        )
    }

    fn children(
        &self,
        account: &str,
        parent_id: Option<&str>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.store_children(account, parent_id)
    }

    fn entry(&self, account: &str, entry_id: &str) -> Result<Option<IndexedRow>, DomainError> {
        self.store_entry(account, entry_id)
    }

    fn sibling_names(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<SiblingNames>, DomainError> {
        self.store_sibling_names(account, entry_ids)
    }

    fn names_taken(
        &self,
        account: &str,
        parent_id: Option<&str>,
        rename_entry_id: Option<&str>,
        items: &[NameCheckItem],
    ) -> Result<NamesTakenResult, DomainError> {
        self.store_names_taken(account, parent_id, rename_entry_id, items)
    }

    fn entries_by_ids(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.store_entries_by_ids(account, entry_ids)
    }

    fn find_ids(
        &self,
        account: &str,
        query: &mypikpak_core::search::ports::FindQuery,
    ) -> Result<Option<mypikpak_core::search::ports::FindHits>, DomainError> {
        self.store_find_ids(account, query)
    }

    fn find_rows(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.store_find_rows(account, entry_ids)
    }

    fn folder_stats(
        &self,
        account: &str,
        folder_id: &str,
        max_rows: u64,
        timeout_ms: u64,
    ) -> Result<Option<mypikpak_domain::drive::FolderStats>, DomainError> {
        self.store_folder_stats(account, folder_id, max_rows, timeout_ms)
    }

    fn facet_entries(
        &self,
        account: &str,
        facet: mypikpak_domain::drive::DriveFacet,
        created_after_ms: Option<i64>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.store_facet_entries(account, facet, created_after_ms)
    }

    fn supports_facet_paging(&self) -> bool {
        true
    }

    fn facet_page(
        &self,
        account: &str,
        request: &FacetPageRequest,
    ) -> Result<FacetPageRows, DomainError> {
        self.store_facet_page(account, request)
    }

    fn recent_created_at_complete(&self, account: &str) -> Result<bool, DomainError> {
        self.store_recent_created_at_complete(account)
    }

    fn active_generation_predates_0008(&self, account: &str) -> Result<bool, DomainError> {
        self.store_active_generation_predates_0008(account)
    }

    fn preview_children(
        &self,
        account: &str,
        parent_ids: &[String],
        limit: usize,
    ) -> Result<Vec<(String, IndexedRow)>, DomainError> {
        self.store_preview_children(account, parent_ids, limit)
    }

    fn folder_coverage(
        &self,
        account: &str,
        parent_id: Option<&str>,
    ) -> Result<FolderCoverage, DomainError> {
        self.store_folder_coverage(account, parent_id)
    }

    fn mark_folder_coverage(
        &self,
        account: &str,
        parent_id: Option<&str>,
        complete: bool,
        last_reconciled_at_ms: Option<i64>,
    ) -> Result<(), DomainError> {
        self.store_mark_folder_coverage(account, parent_id, complete, last_reconciled_at_ms)
    }

    fn mark_generation_folder_coverage(
        &self,
        account: &str,
        generation: i64,
        parent_id: Option<&str>,
        complete: bool,
        last_reconciled_at_ms: Option<i64>,
    ) -> Result<(), DomainError> {
        self.store_mark_generation_folder_coverage(
            account,
            generation,
            parent_id,
            complete,
            last_reconciled_at_ms,
        )
    }

    fn history_list(&self, account: &str, limit: usize) -> Result<Vec<(String, i64)>, DomainError> {
        self.store_history_list(account, limit)
    }

    fn history_record(
        &self,
        account: &str,
        folded_keyword: &str,
        keyword: &str,
        used_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.store_history_record(account, folded_keyword, keyword, used_at_ms)
    }

    fn history_remove(&self, account: &str, folded_keyword: &str) -> Result<(), DomainError> {
        self.store_history_remove(account, folded_keyword)
    }

    fn history_remove_if_used(
        &self,
        account: &str,
        folded_keyword: &str,
        used_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.store_history_remove_if_used(account, folded_keyword, used_at_ms)
    }

    fn history_clear(&self, account: &str) -> Result<(), DomainError> {
        self.store_history_clear(account)
    }

    fn clear_account(&self, account: &str) -> Result<(), DomainError> {
        self.store_clear_account(account)
    }

    fn compact_after_clear(&self) -> Result<(), DomainError> {
        SqliteTransferStore::compact_after_clear(self)
    }

    fn cache_bytes(&self, account: &str) -> Result<u64, DomainError> {
        self.store_cache_bytes(account)
    }

    fn purge_internal_staging(&self, account: &str, generation: i64) -> Result<usize, DomainError> {
        self.store_purge_internal_staging(account, generation)
    }
}

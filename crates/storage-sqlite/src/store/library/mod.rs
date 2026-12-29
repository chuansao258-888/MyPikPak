use super::SqliteTransferStore;
mod entities;
mod metadata;
mod write_ops;
use mypikpak_core::library::ports::{CoverHints, NfoItem};
use mypikpak_domain::{
    error::DomainError,
    library::{NfoMetadata, WriteOp},
};
fn db(_: rusqlite::Error) -> DomainError {
    DomainError::StorageFailed
}

/// Shared `(entity_id, name, work_count)` row shape for entity listing queries.
pub(super) fn entity_id_name_count(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<(i64, String, u64)> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get::<_, i64>(2)?.max(0) as u64,
    ))
}

fn query_rows<T, F>(
    conn: &rusqlite::Connection,
    sql: &str,
    values: &[rusqlite::types::Value],
    map: F,
) -> Result<Vec<T>, DomainError>
where
    F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
{
    let mut statement = conn.prepare(sql).map_err(db)?;
    let mapped = statement
        .query_map(rusqlite::params_from_iter(values), map)
        .map_err(db)?;
    mapped.collect::<rusqlite::Result<Vec<T>>>().map_err(db)
}
mod discover;
mod entity_pages;
mod facets;
#[cfg(test)]
mod h0_perf;
mod organize;
mod photos;
mod roots;
mod subtitle_jobs;
mod tags;
mod work_query;
mod works;

use mypikpak_core::library::LibraryStore;

impl LibraryStore for super::SqliteTransferStore {
    fn now_ms(&self) -> i64 {
        super::now_ms() as i64
    }
    fn roots(
        &self,
        account: &str,
    ) -> Result<Vec<mypikpak_domain::library::LibraryRoot>, mypikpak_domain::error::DomainError>
    {
        roots::roots(self, account)
    }
    fn import_roots(
        &self,
        account: &str,
        root_ids: &[String],
        now_ms: i64,
    ) -> Result<(usize, usize, usize), mypikpak_domain::error::DomainError> {
        roots::import_roots(self, account, root_ids, now_ms)
    }
    fn remove_root(
        &self,
        account: &str,
        root_id: &str,
    ) -> Result<(), mypikpak_domain::error::DomainError> {
        roots::remove_root(self, account, root_id)
    }
    fn roots_contains(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<String>, mypikpak_domain::error::DomainError> {
        roots::roots_contains(self, account, entry_ids)
    }
    fn merge_count(&self, account: &str, folder_ids: &[String]) -> Result<u32, DomainError> {
        roots::merge_count(self, account, folder_ids)
    }
    fn works_page(
        &self,
        account: &str,
        filter: &mypikpak_domain::library::FacetFilter,
        sort: mypikpak_domain::library::WorkSort,
        after: Option<&str>,
        limit: u32,
    ) -> Result<mypikpak_core::library::WorksPage, mypikpak_domain::error::DomainError> {
        works::works_page(self, account, filter, sort, after, limit)
    }
    fn facets(
        &self,
        account: &str,
        filter: &mypikpak_domain::library::FacetFilter,
        kind: &str,
        query: Option<&str>,
        limit: u32,
    ) -> Result<Vec<mypikpak_domain::library::FacetValue>, mypikpak_domain::error::DomainError>
    {
        facets::facets(self, account, filter, kind, query, limit)
    }
    fn entities_page(
        &self,
        account: &str,
        kind: &str,
        sort: mypikpak_domain::library::EntitySort,
        after: Option<&str>,
        query: Option<&str>,
        limit: u32,
    ) -> Result<mypikpak_domain::library::EntityPage, mypikpak_domain::error::DomainError> {
        entity_pages::entities_page(self, account, kind, sort, after, query, limit)
    }
    fn work_detail(
        &self,
        account: &str,
        folder_id: &str,
    ) -> Result<mypikpak_domain::library::WorkDetail, mypikpak_domain::error::DomainError> {
        entity_pages::work_detail(self, account, folder_id)
    }
    fn work_details(
        &self,
        account: &str,
        folder_ids: &[String],
    ) -> Result<Vec<mypikpak_domain::library::WorkDetail>, mypikpak_domain::error::DomainError>
    {
        entity_pages::work_details(self, account, folder_ids)
    }
    fn tags_edit(
        &self,
        account: &str,
        folder_ids: &[String],
        add: &[String],
        remove: &[i64],
        now_ms: i64,
    ) -> Result<mypikpak_domain::library::TagEditResult, mypikpak_domain::error::DomainError> {
        tags::tags_edit(self, account, folder_ids, add, remove, now_ms)
    }
    fn tag_rename(
        &self,
        account: &str,
        entity_id: i64,
        name: &str,
        confirm_merge: bool,
        now_ms: i64,
    ) -> Result<mypikpak_domain::library::TagRenameResult, mypikpak_domain::error::DomainError>
    {
        tags::tag_rename(self, account, entity_id, name, confirm_merge, now_ms)
    }
    fn tag_delete(
        &self,
        account: &str,
        entity_id: i64,
        now_ms: i64,
    ) -> Result<mypikpak_domain::library::TagDeleteResult, mypikpak_domain::error::DomainError>
    {
        tags::tag_delete(self, account, entity_id, now_ms)
    }
    fn set_manual_code(
        &self,
        account: &str,
        folder_id: &str,
        code: Option<&str>,
        now_ms: i64,
    ) -> Result<(), mypikpak_domain::error::DomainError> {
        works::set_manual_code(self, account, folder_id, code, now_ms)
    }
    fn sync_now(
        &self,
        account: &str,
    ) -> Result<mypikpak_core::library::SyncStats, mypikpak_domain::error::DomainError> {
        discover::sync_now(self, account)
    }
    fn sync_parents(
        &self,
        account: &str,
        parent_ids: &[String],
    ) -> Result<mypikpak_core::library::SyncStats, mypikpak_domain::error::DomainError> {
        discover::sync_parents(self, account, parent_ids)
    }
    fn merge_tag_names(&self, account: &str) -> Result<u64, DomainError> {
        tags::merge_tag_names(self, account)
    }
    fn upsert_write_op(&self, account: &str, op: &WriteOp) -> Result<(), DomainError> {
        write_ops::upsert_write_op(self, account, op)
    }
    fn get_write_op(&self, account: &str, id: &str) -> Result<Option<WriteOp>, DomainError> {
        write_ops::get_write_op(self, account, id)
    }
    fn list_incomplete(&self, account: &str) -> Result<Vec<WriteOp>, DomainError> {
        write_ops::list_incomplete(self, account)
    }
    fn delete_write_op(&self, account: &str, id: &str) -> Result<(), DomainError> {
        write_ops::delete_write_op(self, account, id)
    }
    fn get_dmm_prefix(&self, label: &str) -> Result<Option<String>, DomainError> {
        entities::get_dmm_prefix(self, label)
    }
    fn put_dmm_prefix(&self, label: &str, prefix: &str, now: i64) -> Result<(), DomainError> {
        entities::put_dmm_prefix(self, label, prefix, now)
    }
    fn list_removed_values(
        &self,
        account: &str,
        folder: &str,
    ) -> Result<Vec<(String, String)>, DomainError> {
        entities::list_removed_values(self, account, folder)
    }
    fn add_removed_value(
        &self,
        account: &str,
        folder: &str,
        kind: &str,
        value: &str,
        now: i64,
    ) -> Result<(), DomainError> {
        entities::add_removed_value(self, account, folder, kind, value, now)
    }
    fn remove_removed_value(
        &self,
        account: &str,
        folder: &str,
        kind: &str,
        value: &str,
    ) -> Result<(), DomainError> {
        entities::remove_removed_value(self, account, folder, kind, value)
    }
    fn find_actor_avatar(&self, account: &str, name: &str) -> Result<Option<String>, DomainError> {
        entities::find_actor_avatar(self, account, name)
    }
    fn set_actor_avatar(&self, account: &str, name: &str, entry: &str) -> Result<(), DomainError> {
        entities::set_actor_avatar(self, account, name, entry)
    }
    fn write_target(
        &self,
        account: &str,
        folder: &str,
    ) -> Result<(String, Option<String>), DomainError> {
        const TARGET_SQL: &str = "SELECT root_id,CASE WHEN folder_id=root_id THEN (SELECT e.entry_id FROM search_index_entries e JOIN search_index_generations g USING(account_scope,generation) WHERE e.account_scope=?1 AND e.parent_id=?2 AND g.state='active' AND e.category='video' ORDER BY coalesce(e.size_bytes,0) DESC,e.entry_id LIMIT 1) END FROM library_works WHERE account_scope=?1 AND folder_id=?2 AND visible=1";
        let keys = [account.to_owned(), folder.to_owned()];
        self.call_search_read(move |c| {
            c.query_row(TARGET_SQL, keys, |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(db)
        })
    }
    fn work_metadata(&self, account: &str, folder: &str) -> Result<NfoMetadata, DomainError> {
        metadata::work_metadata(self, account, folder)
    }
    fn cover_hints(&self, account: &str, folder: &str) -> Result<CoverHints, DomainError> {
        metadata::cover_hints(self, account, folder)
    }
    fn work_code_kind(&self, account: &str, folder: &str) -> Result<Option<String>, DomainError> {
        metadata::work_code_kind(self, account, folder)
    }
    fn commit_work_metadata(&self, account: &str, op: &WriteOp) -> Result<(), DomainError> {
        metadata::commit_work_metadata(self, account, op)
    }
    fn update_nfo_import(
        &self,
        account: &str,
        item: &NfoItem,
        metadata: Option<&NfoMetadata>,
    ) -> Result<(), DomainError> {
        metadata::update_nfo_import(self, account, item, metadata)
    }
    fn pending_nfos(&self, account: &str) -> Result<Vec<NfoItem>, DomainError> {
        metadata::pending_nfos(self, account)
    }
    fn main_video(
        &self,
        account: &str,
        folder: &str,
    ) -> Result<Option<mypikpak_core::library::ports::MainVideo>, DomainError> {
        subtitle_jobs::main_video(self, account, folder)
    }
    fn subtitle_enqueue(&self, account: &str, folder: &str, now: i64) -> Result<(), DomainError> {
        subtitle_jobs::enqueue(self, account, folder, now)
    }
    fn subtitle_reset_running(&self, account: &str) -> Result<(), DomainError> {
        subtitle_jobs::reset_running(self, account)
    }
    fn subtitle_claim_next(
        &self,
        account: &str,
    ) -> Result<Option<mypikpak_core::library::ports::SubtitleJob>, DomainError> {
        subtitle_jobs::claim_next_pending(self, account)
    }
    fn subtitle_set(
        &self,
        account: &str,
        folder: &str,
        update: &mypikpak_core::library::ports::SubtitleJobUpdate<'_>,
        now: i64,
    ) -> Result<(), DomainError> {
        subtitle_jobs::set(self, account, folder, update, now)
    }
    fn subtitle_fail_quota(
        &self,
        account: &str,
        folder: &str,
        error_code: &str,
        now: i64,
    ) -> Result<Vec<mypikpak_core::library::ports::SubtitleJob>, DomainError> {
        subtitle_jobs::fail_quota(self, account, folder, error_code, now)
    }
    fn subtitle_jobs(
        &self,
        account: &str,
        folders: &[String],
    ) -> Result<Vec<mypikpak_core::library::ports::SubtitleJob>, DomainError> {
        subtitle_jobs::jobs(self, account, folders)
    }
    fn missing_photo_actors(
        &self,
        account: &str,
        now_ms: i64,
        limit: u32,
    ) -> Result<Vec<mypikpak_core::library::ports::MissingPhotoActor>, DomainError> {
        photos::missing_photo_actors(self, account, now_ms, limit)
    }
    fn missing_photo_count(&self, account: &str, now_ms: i64) -> Result<u64, DomainError> {
        photos::missing_photo_count(self, account, now_ms)
    }
    fn photo_work_codes(
        &self,
        account: &str,
        entity_ids: &[i64],
    ) -> Result<Vec<mypikpak_core::library::ports::PhotoWorkCode>, DomainError> {
        photos::photo_work_codes(self, account, entity_ids)
    }
    fn save_actor_photo(
        &self,
        account: &str,
        folded_name: &str,
        state: &str,
        checked_at: i64,
        work_count: u64,
        image: Option<&[u8]>,
    ) -> Result<(), DomainError> {
        photos::save_actor_photo(
            self,
            account,
            folded_name,
            state,
            checked_at,
            work_count,
            image,
        )
    }
    fn actor_photo(
        &self,
        account: &str,
        folded_name: &str,
    ) -> Result<Option<Vec<u8>>, DomainError> {
        photos::actor_photo(self, account, folded_name)
    }
    fn has_actor_photo(&self, account: &str, folded_name: &str) -> Result<bool, DomainError> {
        photos::has_actor_photo(self, account, folded_name)
    }
    fn actor_photos(
        &self,
        account: &str,
        entity_ids: &[i64],
    ) -> Result<Vec<mypikpak_core::library::ports::ActorPhotoRow>, DomainError> {
        photos::actor_photos(self, account, entity_ids)
    }
    fn actor_photo_refs(
        &self,
        account: &str,
        entity_ids: &[i64],
    ) -> Result<Vec<mypikpak_core::library::ports::ActorPhotoRef>, DomainError> {
        photos::actor_photo_refs(self, account, entity_ids)
    }
    fn prune_actor_photos(&self, account: &str) -> Result<(), DomainError> {
        photos::prune_actor_photos(self, account)
    }
    fn organize_read_generation(&self, account: &str) -> Result<Option<i64>, DomainError> {
        organize::read_generation(self, account)
    }
    fn organize_children(
        &self,
        account: &str,
        generation: i64,
        parent_id: &str,
    ) -> Result<mypikpak_domain::library::OrganizeChildren, DomainError> {
        organize::children(self, account, generation, parent_id)
    }
    fn organize_read_path(
        &self,
        account: &str,
        generation: i64,
        id: &str,
    ) -> Result<Vec<mypikpak_domain::library::OrganizeIndexEntry>, DomainError> {
        organize::read_path(self, account, generation, id)
    }
    fn organize_read_nodes(
        &self,
        account: &str,
        generation: i64,
        ids: &[String],
    ) -> Result<Vec<mypikpak_domain::library::OrganizeIndexEntry>, DomainError> {
        organize::read_nodes(self, account, generation, ids)
    }
    fn organize_read_metadata_folders(
        &self,
        account: &str,
        folder_ids: &[String],
    ) -> Result<Vec<String>, DomainError> {
        organize::read_metadata_folders(self, account, folder_ids)
    }
    fn organize_uncovered_folders(
        &self,
        account: &str,
        folder_ids: &[String],
    ) -> Result<Vec<String>, DomainError> {
        organize::uncovered_folders(self, account, folder_ids)
    }
    fn organize_current_entries(
        &self,
        account: &str,
        ids: &[String],
    ) -> Result<Vec<mypikpak_domain::library::OrganizeIndexEntry>, DomainError> {
        organize::current_entries(self, account, ids)
    }
    fn organize_insert_run(
        &self,
        account: &str,
        run: &mypikpak_domain::library::OrganizeRun,
        entries: &[mypikpak_domain::library::OrganizeJournalEntry],
    ) -> Result<(), DomainError> {
        organize::insert_run(self, account, run, entries)
    }
    fn organize_save_run(
        &self,
        account: &str,
        run_id: &str,
        status: mypikpak_domain::library::OrganizeRunStatus,
        error_code: Option<&str>,
        finished_at: Option<i64>,
        updated_at: i64,
    ) -> Result<(), DomainError> {
        organize::save_run(
            self,
            account,
            run_id,
            status,
            error_code,
            finished_at,
            updated_at,
        )
    }
    fn organize_set_wait(
        &self,
        account: &str,
        run_id: &str,
        error_code: Option<&str>,
        resume_at: Option<i64>,
        updated_at: i64,
    ) -> Result<(), DomainError> {
        organize::set_wait(self, account, run_id, error_code, resume_at, updated_at)
    }
    fn organize_prune_finished_runs(
        &self,
        account: &str,
        keep_run_id: &str,
    ) -> Result<(), DomainError> {
        organize::prune_finished_runs(self, account, keep_run_id)
    }
    fn organize_get_run(
        &self,
        account: &str,
        run_id: &str,
    ) -> Result<Option<mypikpak_domain::library::OrganizeRun>, DomainError> {
        organize::get_run(self, account, run_id)
    }
    fn organize_get_run_for_plan(
        &self,
        account: &str,
        plan_id: &str,
    ) -> Result<Option<mypikpak_domain::library::OrganizeRun>, DomainError> {
        organize::get_run_for_plan(self, account, plan_id)
    }
    fn organize_list_runs(
        &self,
        account: &str,
    ) -> Result<Vec<mypikpak_domain::library::OrganizeRun>, DomainError> {
        organize::list_runs(self, account)
    }
    fn organize_list_entries(
        &self,
        account: &str,
        run_id: &str,
    ) -> Result<Vec<mypikpak_domain::library::OrganizeJournalEntry>, DomainError> {
        organize::list_entries(self, account, run_id)
    }
    fn organize_save_entry(
        &self,
        account: &str,
        entry: &mypikpak_domain::library::OrganizeJournalEntry,
    ) -> Result<(), DomainError> {
        organize::save_entry(self, account, entry)
    }
    // reuse-ignore: store port adapter for batched journal save; save_entry is single-row
    fn organize_save_entries(
        &self,
        account: &str,
        entries: &[mypikpak_domain::library::OrganizeJournalEntry],
    ) -> Result<(), DomainError> {
        organize::save_entries(self, account, entries)
    }
}

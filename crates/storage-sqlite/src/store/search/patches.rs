use std::collections::HashMap;

use rusqlite::{OptionalExtension, Transaction, params};

use mypikpak_core::search::ports::{IndexPatch, IndexedEntry, PatchOutcome};
use mypikpak_domain::{drive::EntryKind, error::DomainError};

use crate::store::{SqliteTransferStore, category_str};

use super::rows::{kind_str, storage_error};

pub(super) const UPSERT_ENTRY_SQL: &str = "INSERT INTO search_index_entries(
       account_scope, generation, entry_id, parent_id, display_name, folded_name,
       entry_kind, category, size_bytes, content_hash, modified_at, created_at, starred, shared, uploaded, width, height
     )
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, COALESCE(?14, 0), COALESCE(?15, 0), ?16, ?17)
     ON CONFLICT(account_scope, generation, entry_id) DO UPDATE SET
       parent_id = excluded.parent_id,
       display_name = excluded.display_name,
       folded_name = excluded.folded_name,
       entry_kind = excluded.entry_kind,
       category = excluded.category,
       size_bytes = excluded.size_bytes,
       content_hash = COALESCE(excluded.content_hash, search_index_entries.content_hash),
       modified_at = excluded.modified_at,
       created_at = COALESCE(excluded.created_at, search_index_entries.created_at),
       starred = excluded.starred,
       width = COALESCE(excluded.width, search_index_entries.width),
       height = COALESCE(excluded.height, search_index_entries.height),
       shared = CASE WHEN ?14 IS NULL THEN search_index_entries.shared ELSE excluded.shared END,
       uploaded = CASE WHEN ?15 IS NULL THEN search_index_entries.uploaded ELSE excluded.uploaded END
     WHERE (
       search_index_entries.parent_id,
       search_index_entries.display_name,
       search_index_entries.folded_name,
       search_index_entries.entry_kind,
       search_index_entries.category,
       search_index_entries.size_bytes,
       search_index_entries.content_hash,
       search_index_entries.modified_at,
       search_index_entries.created_at,
       search_index_entries.starred,
       search_index_entries.shared,
       search_index_entries.uploaded,
       search_index_entries.width,
       search_index_entries.height
     ) IS NOT (
       excluded.parent_id,
       excluded.display_name,
       excluded.folded_name,
       excluded.entry_kind,
       excluded.category,
       excluded.size_bytes,
       COALESCE(excluded.content_hash, search_index_entries.content_hash),
       excluded.modified_at,
       COALESCE(excluded.created_at, search_index_entries.created_at),
       excluded.starred,
       CASE WHEN ?14 IS NULL THEN search_index_entries.shared ELSE excluded.shared END,
       CASE WHEN ?15 IS NULL THEN search_index_entries.uploaded ELSE excluded.uploaded END,
       COALESCE(excluded.width, search_index_entries.width),
       COALESCE(excluded.height, search_index_entries.height)
     )";

pub(super) fn upsert_entry_in_tx(
    tx: &Transaction<'_>,
    account: &str,
    generation: i64,
    entry: &IndexedEntry,
) -> Result<(), DomainError> {
    // FB-20 / GATE-C1: scrape staging files never enter the local index.
    if mypikpak_domain::drive::is_internal_staging_name(&entry.display_name) {
        return Ok(());
    }
    // Always use ON CONFLICT DO UPDATE (never INSERT OR REPLACE) so the
    // FTS5 AFTER UPDATE trigger fires and keeps external-content FTS consistent (M7-R3).
    tx.execute(
        UPSERT_ENTRY_SQL,
        params![
            account,
            generation,
            entry.entry_id,
            entry.parent_id,
            entry.display_name,
            entry.folded_name,
            kind_str(entry.entry_kind),
            category_str(entry.category),
            entry
                .size_bytes
                .map(i64::try_from)
                .transpose()
                .map_err(|_| storage_error())?,
            entry.content_hash,
            entry.modified_at_ms,
            entry.created_at_ms,
            i64::from(entry.starred),
            entry.shared.map(i64::from),
            entry.uploaded.map(i64::from),
            entry.width,
            entry.height,
        ],
    )
    .map(|_| ())
    .map_err(|_| storage_error())
}

const DELETE_SUBTREE_SQL: &str = "WITH RECURSIVE subtree(id) AS (
           SELECT ?3
           UNION
           SELECT e.entry_id
           FROM subtree s CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_parent
           WHERE e.account_scope = ?1 AND e.generation = ?2 AND e.parent_id = s.id
         )
         DELETE FROM search_index_entries
         WHERE account_scope = ?1 AND generation = ?2
           AND (?4 OR entry_id <> ?3)
           AND entry_id IN (SELECT id FROM subtree)";

fn delete_subtree_in_tx(
    tx: &Transaction<'_>,
    account: &str,
    generation: i64,
    root_id: &str,
    include_root: bool,
) -> Result<usize, DomainError> {
    tx.execute(
        DELETE_SUBTREE_SQL,
        params![account, generation, root_id, include_root],
    )
    .map_err(|_| storage_error())
}

fn drop_former_children_on_file_conversion_in_tx(
    tx: &Transaction<'_>,
    account: &str,
    generation: i64,
    entry: &IndexedEntry,
) -> Result<usize, DomainError> {
    if entry.entry_kind != EntryKind::File
        || mypikpak_domain::drive::is_internal_staging_name(&entry.display_name)
    {
        return Ok(0);
    }
    let was_folder: Option<bool> = tx
        .prepare_cached(
            "SELECT entry_kind = 'folder' FROM search_index_entries
             WHERE account_scope = ?1 AND generation = ?2 AND entry_id = ?3",
        )
        .map_err(|_| storage_error())?
        .query_row(params![account, generation, entry.entry_id], |row| {
            Ok(row.get::<_, i64>(0)? != 0)
        })
        .optional()
        .map_err(|_| storage_error())?;
    if was_folder == Some(true) {
        return delete_subtree_in_tx(tx, account, generation, &entry.entry_id, false);
    }
    Ok(0)
}

pub(super) fn apply_patches_in_tx(
    tx: &Transaction<'_>,
    account: &str,
    generation: i64,
    patches: &[IndexPatch],
) -> Result<usize, DomainError> {
    let mut removed_rows = 0usize;
    for patch in patches {
        match patch {
            IndexPatch::Upsert(entry) => {
                removed_rows +=
                    drop_former_children_on_file_conversion_in_tx(tx, account, generation, entry)?;
                upsert_entry_in_tx(tx, account, generation, entry)?;
            }
            IndexPatch::Delete(entry_id) => {
                removed_rows += delete_subtree_in_tx(tx, account, generation, entry_id, true)?;
            }
            IndexPatch::Rename {
                entry_id,
                display_name,
                folded_name,
                modified_at_ms,
            } => {
                tx.execute(
                    "UPDATE search_index_entries
                     SET display_name = ?4, folded_name = ?5,
                         modified_at = COALESCE(?6, modified_at)
                     WHERE account_scope = ?1 AND generation = ?2 AND entry_id = ?3",
                    params![
                        account,
                        generation,
                        entry_id,
                        display_name,
                        folded_name,
                        modified_at_ms
                    ],
                )
                .map_err(|_| storage_error())?;
            }
            IndexPatch::SetStarred { entry_id, starred } => {
                tx.execute(
                    "UPDATE search_index_entries
                     SET starred = ?4
                     WHERE account_scope = ?1 AND generation = ?2 AND entry_id = ?3",
                    params![account, generation, entry_id, i64::from(*starred)],
                )
                .map_err(|_| storage_error())?;
            }
            IndexPatch::SetCreatedAt {
                entry_id,
                created_at_ms,
            } => {
                tx.execute(
                    "UPDATE search_index_entries
                     SET created_at = ?4
                     WHERE account_scope = ?1 AND generation = ?2 AND entry_id = ?3",
                    params![account, generation, entry_id, created_at_ms],
                )
                .map_err(|_| storage_error())?;
            }
            IndexPatch::Move {
                entry_id,
                parent_id,
                display_name,
                folded_name,
            } => {
                tx.execute(
                    "UPDATE search_index_entries
                     SET parent_id = ?4,
                         display_name = COALESCE(?5, display_name),
                         folded_name = COALESCE(?6, folded_name)
                     WHERE account_scope = ?1 AND generation = ?2 AND entry_id = ?3",
                    params![
                        account,
                        generation,
                        entry_id,
                        parent_id,
                        display_name,
                        folded_name
                    ],
                )
                .map_err(|_| storage_error())?;
            }
            IndexPatch::ReconcileParent { parent_id, entries } => {
                removed_rows +=
                    reconcile_parent_in_tx(tx, account, generation, parent_id.as_deref(), entries)?;
            }
        }
    }
    Ok(removed_rows)
}

fn reconcile_parent_in_tx(
    tx: &Transaction<'_>,
    account: &str,
    generation: i64,
    parent_id: Option<&str>,
    entries: &[IndexedEntry],
) -> Result<usize, DomainError> {
    let keep: HashMap<&str, EntryKind> = entries
        .iter()
        .map(|entry| (entry.entry_id.as_str(), entry.entry_kind))
        .collect();
    let existing: Vec<(String, bool)> = {
        let mut stmt = tx
            .prepare_cached(
                "SELECT entry_id, entry_kind = 'folder' FROM search_index_entries
                 WHERE account_scope = ?1 AND generation = ?2 AND parent_id IS ?3",
            )
            .map_err(|_| storage_error())?;
        let rows = stmt
            .query_map(params![account, generation, parent_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? != 0))
            })
            .map_err(|_| storage_error())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|_| storage_error())?
    };
    let mut removed = 0usize;
    for (old_id, is_folder) in existing {
        if let Some(kind) = keep.get(old_id.as_str()) {
            if is_folder && *kind == EntryKind::File {
                // A conversion keeps the entry ID. Delete descendants before
                // upserting the file, so the FTS update and deletes commit together.
                removed += delete_subtree_in_tx(tx, account, generation, &old_id, false)?;
            }
        } else {
            if is_folder {
                removed += delete_subtree_in_tx(tx, account, generation, &old_id, true)?;
            } else {
                removed += tx
                    .execute(
                        "DELETE FROM search_index_entries
                     WHERE account_scope = ?1 AND generation = ?2 AND entry_id = ?3",
                        params![account, generation, old_id],
                    )
                    .map_err(|_| storage_error())?;
            }
        }
    }
    for entry in entries {
        upsert_entry_in_tx(tx, account, generation, entry)?;
    }
    Ok(removed)
}

impl SqliteTransferStore {
    /// Test observability: queued foreground and background writer jobs.
    #[doc(hidden)]
    pub fn writer_queue_lengths_for_test(&self) -> (usize, usize) {
        let state = self
            .queue
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (state.foreground.len(), state.background.len())
    }

    /// FB-20 / W1219-PR-16, SC-A1: reads candidate staging rows on the read
    /// pool without touching the writer, then deletes only rows that still
    /// carry the exact `display_name` that was read. DELETE fires the
    /// `search_index_entries_ad` trigger so the external-content FTS table
    /// stays consistent. `is_internal_staging_name` remains the single
    /// predicate.
    pub(super) fn store_purge_internal_staging(
        &self,
        account: &str,
        generation: i64,
    ) -> Result<usize, DomainError> {
        let read_account = account.to_owned();
        let read_candidates: Vec<(String, String)> = self.call_search_read(move |conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT entry_id, display_name FROM search_index_entries
                     INDEXED BY search_index_entries_name
                     WHERE account_scope = ?1 AND generation = ?2
                       AND folded_name >= '.' AND folded_name < '/'
                       AND display_name LIKE '.%.mpk-%.tmp'",
                )
                .map_err(|_| storage_error())?;
            let rows = stmt
                .query_map(params![read_account, generation], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(|_| storage_error())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|_| storage_error())
        })?;
        let candidates: Vec<(String, String)> = read_candidates
            .into_iter()
            .filter(|(_, display_name)| {
                mypikpak_domain::drive::is_internal_staging_name(display_name)
            })
            .collect();
        if candidates.is_empty() {
            return Ok(0);
        }
        let account = account.to_owned();
        self.call_search_background(move |conn| {
            let mut deleted = 0usize;
            for (entry_id, display_name) in candidates {
                deleted += conn
                    .execute(
                        "DELETE FROM search_index_entries
                         WHERE account_scope = ?1 AND generation = ?2
                           AND entry_id = ?3 AND display_name = ?4",
                        params![account, generation, entry_id, display_name],
                    )
                    .map_err(|_| storage_error())?;
            }
            Ok(deleted)
        })
    }

    pub(super) fn store_apply_active_patches(
        &self,
        account: &str,
        patches: &[IndexPatch],
        new_sync_time: Option<&str>,
    ) -> Result<PatchOutcome, DomainError> {
        let account = account.to_owned();
        let patches = patches.to_vec();
        let new_sync_time = new_sync_time.map(str::to_owned);
        self.call_search(move |conn| {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|_| storage_error())?;
            let target: Option<(i64, bool)> = tx
                .query_row(
                    "SELECT generation, state = 'active' FROM search_index_generations
                     WHERE account_scope = ?1 AND state IN ('active', 'building')
                     ORDER BY CASE WHEN state = 'active' THEN 0 ELSE 1 END, generation DESC
                     LIMIT 1",
                    params![account],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)? == 1)),
                )
                .optional()
                .map_err(|_| storage_error())?;
            let Some((generation, is_active)) = target else {
                return Ok(PatchOutcome::default());
            };
            let removed_rows = apply_patches_in_tx(&tx, &account, generation, &patches)?;
            if is_active && let Some(sync_time) = new_sync_time.as_deref() {
                tx.execute(
                    "UPDATE search_index_generations
                     SET sync_time = ?3
                     WHERE account_scope = ?1 AND generation = ?2",
                    params![account, generation, sync_time],
                )
                .map_err(|_| storage_error())?;
            }
            tx.commit()
                .map(|()| PatchOutcome {
                    applied: true,
                    removed_rows,
                })
                .map_err(|_| storage_error())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::DELETE_SUBTREE_SQL;
    use crate::store::search::{
        assert_parent_index_plan, explain_query_plan, sc_a6_parent_index_fixture,
    };

    /// SC-A6: the recursive step seeds from the tree and probes
    /// `idx_search_entries_parent` with account, generation and parent_id
    /// bound. Production databases have no sqlite_stat1, so the fixture runs
    /// without ANALYZE.
    #[test]
    fn sc_a6_delete_subtree_walks_parent_index() {
        let conn = sc_a6_parent_index_fixture();
        let joined = explain_query_plan(
            &conn,
            DELETE_SUBTREE_SQL,
            rusqlite::params!["a", 1_i64, "root", false],
        );
        assert_parent_index_plan(&joined);
    }
}

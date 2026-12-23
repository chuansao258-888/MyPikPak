//! BRN-05: read-only sibling-name lookup over the local index.

use std::cell::Cell;
use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use mypikpak_core::search::{
    fold_name,
    ports::{NameCheckItem, NameCheckResult, NamesTakenResult, SiblingNames},
};
use mypikpak_domain::{
    drive::{EntryKind, suggested_name},
    error::DomainError,
    limits,
};

use crate::store::SqliteTransferStore;

use super::{
    query::selected_generation,
    rows::{account_generation_values, in_placeholders, kind_str, storage_error},
};

/// NAM-2: one exact-name probe in the checked folder. `folded_name` is bound so
/// the `search_index_entries_name` index covers the lookup; `?7 IS NULL` keeps
/// create lookups (no renamed entry) from filtering every row.
const NAMES_TAKEN_SQL: &str =
    "SELECT entry_id FROM search_index_entries INDEXED BY search_index_entries_name
     WHERE account_scope = ?1 AND generation = ?2 AND folded_name = ?3
       AND display_name = ?4 AND parent_id IS ?5 AND entry_kind = ?6
       AND (?7 IS NULL OR entry_id <> ?7)
     LIMIT 1";

fn find_same_name(
    conn: &Connection,
    account: &str,
    generation: i64,
    name: &str,
    kind: EntryKind,
    parent_id: Option<&str>,
    excluded: Option<&str>,
) -> Result<Option<String>, DomainError> {
    let folded = fold_name(name);
    conn.prepare_cached(NAMES_TAKEN_SQL)
        .map_err(|_| storage_error())?
        .query_row(
            params![
                account,
                generation,
                folded.as_str(),
                name,
                parent_id,
                kind_str(kind),
                excluded,
            ],
            |row| row.get(0),
        )
        .optional()
        .map_err(|_| storage_error())
}

impl SqliteTransferStore {
    /// NAM-2: exact-name lookups in one folder of the selected generation.
    // reuse-ignore: SQL side of the SearchIndexStore::names_taken port
    pub(super) fn store_names_taken(
        &self,
        account: &str,
        parent_id: Option<&str>,
        rename_entry_id: Option<&str>,
        items: &[NameCheckItem],
    ) -> Result<NamesTakenResult, DomainError> {
        if items.is_empty() || items.len() > limits::SEARCH_NAMES_TAKEN_MAX_ITEMS {
            return Err(DomainError::InvalidInput);
        }
        let account = account.to_owned();
        let parent_id = parent_id.map(str::to_owned);
        let rename_entry_id = rename_entry_id.map(str::to_owned);
        let items = items.to_vec();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Err(storage_error());
            };
            let (checked_parent, excluded) = match rename_entry_id.as_deref() {
                Some(entry_id) => {
                    let parent: Option<Option<String>> = conn
                        .query_row(
                            "SELECT parent_id FROM search_index_entries
                             WHERE account_scope = ?1 AND generation = ?2 AND entry_id = ?3",
                            params![account.as_str(), generation, entry_id],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(|_| storage_error())?;
                    let Some(parent) = parent else {
                        return Err(DomainError::DriveNotFound);
                    };
                    (parent, Some(entry_id.to_owned()))
                }
                None => (parent_id, None),
            };
            let mut results = Vec::with_capacity(items.len());
            for item in &items {
                let taken_by = find_same_name(
                    conn,
                    &account,
                    generation,
                    &item.name,
                    item.kind,
                    checked_parent.as_deref(),
                    excluded.as_deref(),
                )?;
                let is_file = item.kind == EntryKind::File;
                let suggested = if taken_by.is_some() {
                    // A taken name searches up to 100 numbered candidates; a free
                    // name only needs its first candidate, so upload batches stay
                    // at one statement per requested name.
                    let lookup_error = Cell::new(None);
                    let free = suggested_name(&item.name, is_file, |candidate| {
                        if lookup_error.get().is_some() {
                            return true;
                        }
                        match find_same_name(
                            conn,
                            &account,
                            generation,
                            candidate,
                            item.kind,
                            checked_parent.as_deref(),
                            excluded.as_deref(),
                        ) {
                            Ok(found) => found.is_some(),
                            Err(error) => {
                                lookup_error.set(Some(error));
                                true
                            }
                        }
                    });
                    if let Some(error) = lookup_error.get() {
                        return Err(error);
                    }
                    free
                } else {
                    suggested_name(&item.name, is_file, |_| false)
                };
                results.push(NameCheckResult {
                    taken: taken_by.is_some(),
                    taken_by,
                    suggested_name: suggested,
                });
            }
            Ok(NamesTakenResult {
                parent_id: checked_parent,
                items: results,
            })
        })
    }

    /// BRN-05: parent + other child names for each requested entry, read from
    /// the selected generation through `idx_search_entries_parent`. Entries
    /// absent from the index are omitted from the result.
    pub(super) fn store_sibling_names(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<SiblingNames>, DomainError> {
        if entry_ids.is_empty() || entry_ids.len() > limits::SEARCH_SIBLING_NAMES_MAX_IDS {
            return Err(DomainError::InvalidInput);
        }
        let account = account.to_owned();
        let entry_ids = entry_ids.to_vec();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                // No index to answer from: the UI shows the "cannot check" warning.
                return Err(storage_error());
            };
            let mut parents: HashMap<String, Option<String>> = HashMap::new();
            for chunk in entry_ids.chunks(limits::SQL_IN_CHUNK_ROWS) {
                let placeholders = in_placeholders(3, chunk.len());
                let sql = format!(
                    "SELECT entry_id, parent_id FROM search_index_entries
                     WHERE account_scope = ?1 AND generation = ?2 AND entry_id IN ({placeholders})"
                );
                let values = account_generation_values(&account, generation, chunk);
                let mut statement = conn.prepare_cached(&sql).map_err(|_| storage_error())?;
                let rows = statement
                    .query_map(params_from_iter(values.iter()), |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                    })
                    .map_err(|_| storage_error())?;
                for row in rows {
                    let (entry_id, parent_id) = row.map_err(|_| storage_error())?;
                    parents.insert(entry_id, parent_id);
                }
            }

            // One child query per distinct parent, reused for every entry below it.
            let mut children: HashMap<Option<String>, Vec<(String, String)>> = HashMap::new();
            for parent_id in parents.values() {
                if children.contains_key(parent_id) {
                    continue;
                }
                let mut statement = conn
                    .prepare_cached(
                        "SELECT entry_id, display_name FROM search_index_entries
                         INDEXED BY idx_search_entries_parent
                         WHERE account_scope = ?1 AND generation = ?2 AND parent_id IS ?3",
                    )
                    .map_err(|_| storage_error())?;
                let rows = statement
                    .query_map(params![account, generation, parent_id], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })
                    .map_err(|_| storage_error())?;
                let mut names = Vec::new();
                for row in rows {
                    names.push(row.map_err(|_| storage_error())?);
                }
                children.insert(parent_id.clone(), names);
            }

            let mut out = Vec::new();
            for entry_id in entry_ids {
                let Some(parent_id) = parents.get(&entry_id) else {
                    continue;
                };
                let sibling_names = children
                    .get(parent_id)
                    .map(|children| {
                        children
                            .iter()
                            .filter(|(child_id, _)| child_id != &entry_id)
                            .map(|(_, name)| name.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                out.push(SiblingNames {
                    entry_id,
                    parent_id: parent_id.clone(),
                    sibling_names,
                });
            }
            Ok(out)
        })
    }
}

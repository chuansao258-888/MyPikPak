//! BRN-05: read-only sibling-name lookup over the local index.

use std::collections::HashMap;

use rusqlite::{params, params_from_iter, types::Value};

use mypikpak_core::search::ports::SiblingNames;
use mypikpak_domain::error::DomainError;

use crate::store::SqliteTransferStore;

use super::{query::selected_generation, rows::storage_error};

/// Host parameters per batched id read; well under SQLite's smallest limit.
const ENTRIES_BY_IDS_CHUNK: usize = 400;

/// BRN-05: upper bound for one sibling lookup batch.
const SIBLING_NAMES_MAX_IDS: usize = 500;

impl SqliteTransferStore {
    /// BRN-05: parent + other child names for each requested entry, read from
    /// the selected generation through `idx_search_entries_parent`. Entries
    /// absent from the index are omitted from the result.
    pub(super) fn store_sibling_names(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<SiblingNames>, DomainError> {
        if entry_ids.is_empty() || entry_ids.len() > SIBLING_NAMES_MAX_IDS {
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
            for chunk in entry_ids.chunks(ENTRIES_BY_IDS_CHUNK) {
                let placeholders = (0..chunk.len())
                    .map(|index| format!("?{}", index + 3))
                    .collect::<Vec<_>>()
                    .join(",");
                let sql = format!(
                    "SELECT entry_id, parent_id FROM search_index_entries
                     WHERE account_scope = ?1 AND generation = ?2 AND entry_id IN ({placeholders})"
                );
                let mut values = Vec::with_capacity(chunk.len() + 2);
                values.push(Value::Text(account.clone()));
                values.push(Value::Integer(generation));
                values.extend(chunk.iter().cloned().map(Value::Text));
                let mut statement = conn.prepare_cached(&sql).map_err(|_| storage_error())?;
                let rows = statement
                    .query_map(params_from_iter(values), |row| {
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

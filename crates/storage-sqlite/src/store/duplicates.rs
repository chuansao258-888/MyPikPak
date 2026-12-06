use std::collections::HashMap;

use mypikpak_core::duplicates::DuplicatesStore;
use mypikpak_domain::{
    drive::EntryId,
    duplicates::{
        DuplicateCoverage, DuplicateEntry, DuplicateGroup, DuplicateQuery, DuplicateResult,
        DuplicateScope,
    },
    error::DomainError,
};
use rusqlite::{OptionalExtension, params, params_from_iter, types::Value};

use super::SqliteTransferStore;

fn storage_error() -> DomainError {
    DomainError::StorageFailed
}

impl SqliteTransferStore {
    pub(super) fn store_duplicates(
        &self,
        account: &str,
        query: &DuplicateQuery,
    ) -> Result<DuplicateResult, DomainError> {
        let account = account.to_owned();
        let query = query.clone();
        self.call_search_read(move |conn| {
            let generation: Option<i64> = conn
                .query_row(
                    "SELECT generation FROM search_index_generations
                     WHERE account_scope=?1 AND state IN ('active','building')
                     ORDER BY CASE state WHEN 'active' THEN 0 ELSE 1 END, generation DESC LIMIT 1",
                    params![account],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|_| storage_error())?;
            let Some(generation) = generation else {
                return Ok(DuplicateResult {
                    generation: None,
                    coverage: DuplicateCoverage::default(),
                    groups: Vec::new(),
                });
            };

            let (files, files_with_hash): (i64, i64) = conn
                .query_row(
                    "SELECT
                       (SELECT COUNT(*) FROM search_index_entries INDEXED BY idx_search_entries_files
                        WHERE account_scope=?1 AND generation=?2 AND entry_kind='file'),
                       (SELECT COUNT(*) FROM search_index_entries INDEXED BY idx_search_entries_content_hash
                        WHERE account_scope=?1 AND generation=?2 AND entry_kind='file'
                          AND content_hash IS NOT NULL)",
                    params![account, generation],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(|_| storage_error())?;
            let building: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM search_index_generations
                     WHERE account_scope=?1 AND state='building')",
                    params![account],
                    |row| row.get(0),
                )
                .map_err(|_| storage_error())?;

            let mut values = vec![Value::Text(account.clone()), Value::Integer(generation)];
            let mut cte = "WITH".to_owned();
            let mut scope_filter = String::new();
            match &query.scope {
                DuplicateScope::All => {}
                DuplicateScope::Folder { id, recursive } => {
                    let folder_parameter = values.len() + 1;
                    values.push(Value::Text(id.0.clone()));
                    if *recursive {
                        cte = format!(
                            "WITH RECURSIVE scope(id,depth) AS (
                               SELECT ?{folder_parameter},0
                               UNION
                               SELECT e.entry_id,s.depth+1 FROM scope s
                               CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_parent
                               WHERE e.account_scope=?1 AND e.generation=?2 AND e.parent_id=s.id AND s.depth<64
                             ),"
                        );
                        scope_filter = " AND e.entry_id IN (SELECT id FROM scope)".into();
                    } else {
                        scope_filter = format!(
                            " AND e.parent_id=?{folder_parameter}"
                        );
                    }
                }
                DuplicateScope::Entries(ids) => {
                    if ids.is_empty() {
                        return Ok(DuplicateResult {
                            generation: Some(generation),
                            coverage: DuplicateCoverage {
                                files: files.max(0) as u64,
                                files_with_hash: files_with_hash.max(0) as u64,
                                building,
                            },
                            groups: Vec::new(),
                        });
                    }
                    let first = values.len() + 1;
                    values.extend(ids.iter().map(|id| Value::Text(id.0.clone())));
                    let placeholders = (first..first + ids.len())
                        .map(|index| format!("?{index}"))
                        .collect::<Vec<_>>()
                        .join(",");
                    scope_filter = format!(" AND e.entry_id IN ({placeholders})");
                }
            }
            let min_parameter = values.len() + 1;
            values.push(Value::Integer(
                i64::try_from(query.min_size_bytes).unwrap_or(i64::MAX),
            ));
            let category_filter = if query.categories.is_empty() {
                String::new()
            } else {
                let first = values.len() + 1;
                values.extend(query.categories.iter().map(|category| {
                    Value::Text(match category {
                        mypikpak_domain::drive::EntryCategory::Folder => "folder",
                        mypikpak_domain::drive::EntryCategory::Video => "video",
                        mypikpak_domain::drive::EntryCategory::Image => "image",
                        mypikpak_domain::drive::EntryCategory::Audio => "audio",
                        mypikpak_domain::drive::EntryCategory::Doc => "doc",
                        mypikpak_domain::drive::EntryCategory::Archive => "archive",
                        mypikpak_domain::drive::EntryCategory::Other => "other",
                    }.into())
                }));
                let placeholders = (first..first + query.categories.len())
                    .map(|index| format!("?{index}"))
                    .collect::<Vec<_>>()
                    .join(",");
                format!(" AND e.category IN ({placeholders})")
            };
            // Both forced indexes are partial over hashed positive-size files;
            // the aggregate and row lookup therefore inherit those predicates.
            let sql = format!(
                "{cte} duplicate_groups AS (
                   SELECT e.content_hash,e.size_bytes
                       ,COUNT(*) AS entries_count
                   FROM search_index_entries e INDEXED BY idx_search_entries_content_hash
                   WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
                     AND e.content_hash IS NOT NULL AND e.size_bytes>0
                     AND e.size_bytes>=?{min_parameter}{scope_filter}{category_filter}
                   GROUP BY e.content_hash,e.size_bytes HAVING COUNT(*)>1
                 ), membership_counts AS (
                   SELECT entry_id,COUNT(*) AS memberships FROM local_collection_items
                   WHERE account_scope=?1 GROUP BY entry_id
                 )
                 SELECT e.entry_id,e.parent_id,e.display_name,g.content_hash,g.size_bytes,g.entries_count,
                        e.modified_at,e.created_at,e.starred,COALESCE(mc.memberships,0)
                 FROM duplicate_groups g
                 CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_content_hash_rows
                 LEFT JOIN membership_counts mc ON mc.entry_id=e.entry_id"
            );
            let sql = format!(
                "{sql} WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
                   AND e.content_hash=g.content_hash AND e.size_bytes=g.size_bytes
                   {scope_filter}{category_filter}"
            );
            let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
            let mut rows = statement
                .query(params_from_iter(values.iter()))
                .map_err(|_| storage_error())?;
            let mut result_groups: Vec<DuplicateGroup> = Vec::new();
            let mut parents_needed = false;
            while let Some(row) = rows.next().map_err(|_| storage_error())? {
                let hash = row
                    .get_ref(3)
                    .map_err(|_| storage_error())?
                    .as_str()
                    .map_err(|_| storage_error())?;
                let size_bytes = row.get::<_, i64>(4).map_err(|_| storage_error())?.max(0) as u64;
                let entries_count = row.get::<_, i64>(5).map_err(|_| storage_error())?.max(0) as usize;
                if result_groups.last().is_none_or(|group| {
                    group.content_hash != hash || group.size_bytes != size_bytes
                }) {
                    result_groups.push(DuplicateGroup {
                        content_hash: hash.to_owned(),
                        size_bytes,
                        entries: Vec::with_capacity(entries_count),
                    });
                }
                let parent_id: Option<String> = row.get(1).map_err(|_| storage_error())?;
                parents_needed |= parent_id.is_some();
                result_groups.last_mut().expect("group was just created").entries.push(
                    DuplicateEntry {
                        id: EntryId(row.get(0).map_err(|_| storage_error())?),
                        parent_id: parent_id.map(EntryId),
                        name: row.get(2).map_err(|_| storage_error())?,
                        parent_path: String::new(),
                        modified_at_ms: row.get(6).map_err(|_| storage_error())?,
                        created_at_ms: row.get(7).map_err(|_| storage_error())?,
                        starred: row.get::<_, i64>(8).map_err(|_| storage_error())? != 0,
                        in_collections: row.get::<_, i64>(9).map_err(|_| storage_error())?.max(0) as u32,
                    },
                );
            }
            drop(rows);
            drop(statement);

            let mut parents = HashMap::new();
            if parents_needed {
                let mut parent_statement = conn
                    .prepare("SELECT entry_id,parent_id,display_name FROM search_index_entries WHERE account_scope=?1 AND generation=?2")
                    .map_err(|_| storage_error())?;
                let parent_rows = parent_statement
                    .query_map(params![account, generation], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, String>(2)?))
                    })
                    .map_err(|_| storage_error())?;
                for row in parent_rows {
                    let (id, parent, name) = row.map_err(|_| storage_error())?;
                    parents.insert(id, (parent, name));
                }
            }

            for group in &mut result_groups {
                for entry in &mut group.entries {
                    if let Some(parent_id) = entry.parent_id.as_ref() {
                        let mut components = Vec::new();
                        let mut parent = Some(parent_id.0.as_str());
                        for _ in 0..64 {
                            let Some(id) = parent else { break };
                            let Some((next, name)) = parents.get(id) else { break };
                            components.push(name.as_str());
                            parent = next.as_deref();
                        }
                        components.reverse();
                        entry.parent_path = components.join(" / ");
                    }
                }
                group.entries.sort_by(|left, right| {
                    (left.created_at_ms.is_none(), left.created_at_ms, &left.id.0)
                        .cmp(&(right.created_at_ms.is_none(), right.created_at_ms, &right.id.0))
                });
            }
            result_groups.sort_by(|left, right| {
                let left_freed = left.size_bytes as u128 * left.entries.len().saturating_sub(1) as u128;
                let right_freed = right.size_bytes as u128 * right.entries.len().saturating_sub(1) as u128;
                right_freed.cmp(&left_freed).then_with(|| left.content_hash.cmp(&right.content_hash))
            });
            Ok(DuplicateResult {
                generation: Some(generation),
                coverage: DuplicateCoverage {
                    files: files.max(0) as u64,
                    files_with_hash: files_with_hash.max(0) as u64,
                    building,
                },
                groups: result_groups,
            })
        })
    }
}

impl DuplicatesStore for SqliteTransferStore {
    fn duplicates(
        &self,
        account: &str,
        query: &DuplicateQuery,
    ) -> Result<DuplicateResult, DomainError> {
        self.store_duplicates(account, query)
    }
}

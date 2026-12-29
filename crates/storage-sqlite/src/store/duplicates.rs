use std::collections::HashMap;

use mypikpak_core::duplicates::{CancelFlag, DuplicatesStore};
use mypikpak_domain::{
    drive::EntryId,
    duplicates::{
        DuplicateCoverage, DuplicateEntry, DuplicateFolder, DuplicateGroup, DuplicateQuery,
        DuplicateResult, DuplicateScope,
    },
    error::DomainError,
};
use rusqlite::{ErrorCode, params, params_from_iter, types::Value};

use super::search::{labels::resolve_location_labels, selected_generation};

use super::SqliteTransferStore;

const PROGRESS_HANDLER_STEPS: std::ffi::c_int = 1000;
const RECURSIVE_FOLDER_SINGLE_PASS_THRESHOLD: i64 = 200_000;

fn storage_error() -> DomainError {
    DomainError::StorageFailed
}

fn map_sql_error(error: rusqlite::Error, cancel: &CancelFlag) -> DomainError {
    if cancel.is_cancelled() {
        return DomainError::Cancelled;
    }
    if matches!(
        error,
        rusqlite::Error::SqliteFailure(ref err, _) if err.code == ErrorCode::OperationInterrupted
    ) {
        return DomainError::Cancelled;
    }
    storage_error()
}

fn with_progress_handler<T>(
    conn: &mut rusqlite::Connection,
    cancel: &CancelFlag,
    body: impl FnOnce(&rusqlite::Connection) -> Result<T, DomainError>,
) -> Result<T, DomainError> {
    struct Guard<'a>(&'a mut rusqlite::Connection);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            let _ = self.0.progress_handler(0, Option::<fn() -> bool>::None);
        }
    }
    let handler_cancel = cancel.clone();
    conn.progress_handler(
        PROGRESS_HANDLER_STEPS,
        Some(move || handler_cancel.is_cancelled()),
    )
    .map_err(|error| map_sql_error(error, cancel))?;
    let guard = Guard(conn);
    body(guard.0)
}

const DUPLICATE_FOLDER_WALK_SQL: &str = "WITH RECURSIVE chain(id,parent_id) AS (
  SELECT e.entry_id,e.parent_id
  FROM json_each(?3) p
  CROSS JOIN search_index_entries e INDEXED BY sqlite_autoindex_search_index_entries_1
  WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_id=p.value
  UNION
  SELECT e.entry_id,e.parent_id
  FROM chain
  CROSS JOIN search_index_entries e INDEXED BY sqlite_autoindex_search_index_entries_1
  WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_id=chain.parent_id
)
SELECT chain.id,chain.parent_id,
  EXISTS(SELECT 1 FROM library_works w
         WHERE w.account_scope=?1 AND w.folder_id=chain.id AND w.visible=1)
FROM chain
ORDER BY chain.id";

const DUPLICATE_FOLDER_SINGLE_SQL: &str = "SELECT p.value,
  (SELECT COUNT(*)=1 AND MAX(child.entry_kind)='file'
   FROM (
     SELECT entry_kind FROM search_index_entries INDEXED BY idx_search_entries_parent
     WHERE account_scope=?1 AND generation=?2 AND parent_id=p.value
     LIMIT 2
   ) child)
FROM json_each(?3) p";

impl SqliteTransferStore {
    /// The folder-chain statement used by `duplicates_find` (for its query-plan guard).
    #[doc(hidden)]
    pub fn duplicate_folder_walk_sql() -> &'static str {
        DUPLICATE_FOLDER_WALK_SQL
    }

    /// The recursive-folder statement used by `duplicates_find` (for its query-plan guard).
    #[doc(hidden)]
    pub fn duplicate_recursive_folder_sql() -> String {
        build_recursive_folder_duplicates_sql(3, 4, "")
    }

    /// The single-pass recursive-folder statement used above the file threshold (for its query-plan guard).
    #[doc(hidden)]
    pub fn duplicate_large_recursive_folder_sql() -> String {
        build_large_recursive_folder_duplicates_sql(3, 4, "")
    }

    /// Runs `duplicates_find` with an explicit choice between the two-pass and single-pass recursive-folder statements.
    #[doc(hidden)]
    pub fn duplicates_recursive_mode(
        &self,
        account: &str,
        query: &DuplicateQuery,
        cancel: &CancelFlag,
        single_pass: bool,
    ) -> Result<DuplicateResult, DomainError> {
        self.store_duplicates_with_mode(account, query, cancel, Some(single_pass))
    }

    /// The non-recursive-folder statement used by `duplicates_find` (for its query-plan guard).
    #[doc(hidden)]
    pub fn duplicate_direct_folder_sql() -> String {
        build_direct_folder_duplicates_sql(3, 4, "")
    }

    /// The chosen-entries statement used by `duplicates_find` (for its query-plan guard).
    #[doc(hidden)]
    pub fn duplicate_entries_sql() -> String {
        build_entries_duplicates_sql(3, 4, "")
    }

    pub(super) fn store_duplicates(
        &self,
        account: &str,
        query: &DuplicateQuery,
        cancel: &CancelFlag,
    ) -> Result<DuplicateResult, DomainError> {
        self.store_duplicates_with_mode(account, query, cancel, None)
    }

    // reuse-ignore: body of store_duplicates with a test seam; query_local is the search by name
    fn store_duplicates_with_mode(
        &self,
        account: &str,
        query: &DuplicateQuery,
        cancel: &CancelFlag,
        force_single_pass: Option<bool>,
    ) -> Result<DuplicateResult, DomainError> {
        if cancel.is_cancelled() {
            return Err(DomainError::Cancelled);
        }
        let account = account.to_owned();
        let query = query.clone();
        let cancel = cancel.clone();
        self.dispatch(super::StoreLane::Read, move |conn| {
            Ok(with_progress_handler(conn, &cancel, |conn| {
                if cancel.is_cancelled() {
                    return Err(DomainError::Cancelled);
                }

                let generation = selected_generation(conn, &account).map_err(|error| {
                    if cancel.is_cancelled() {
                        DomainError::Cancelled
                    } else {
                        error
                    }
                })?;
                let Some(generation) = generation else {
                    return Ok(DuplicateResult {
                        generation: None,
                        coverage: DuplicateCoverage::default(),
                        groups: Vec::new(),
                        folders: Vec::new(),
                    });
                };

                let building: bool = conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM search_index_generations
                     WHERE account_scope=?1 AND state='building')",
                        params![account],
                        |row| row.get(0),
                    )
                    .map_err(|error| map_sql_error(error, &cancel))?;

                let mut values = vec![Value::Text(account.clone()), Value::Integer(generation)];
                let scope_param = match &query.scope {
                    DuplicateScope::All => None,
                    DuplicateScope::Folder { id, .. } => {
                        let param = values.len() + 1;
                        values.push(Value::Text(id.0.clone()));
                        Some(param)
                    }
                    DuplicateScope::Entries(ids) => {
                        if ids.is_empty() {
                            return Ok(DuplicateResult {
                                generation: Some(generation),
                                coverage: DuplicateCoverage {
                                    files: 0,
                                    files_with_hash: 0,
                                    building,
                                },
                                groups: Vec::new(),
                                folders: Vec::new(),
                            });
                        }
                        let param = values.len() + 1;
                        let encoded_ids = json_array(ids.iter().map(|id| id.0.as_str()));
                        values.push(Value::Text(encoded_ids));
                        Some(param)
                    }
                };
                let (files, files_with_hash) =
                    query_coverage(conn, &query.scope, &values, scope_param, &cancel)?;

                let min_parameter = values.len() + 1;
                values.push(Value::Integer(
                    i64::try_from(query.min_size_bytes).unwrap_or(i64::MAX),
                ));
                let category_filter = if query.categories.is_empty() {
                    String::new()
                } else {
                    let first = values.len() + 1;
                    values.extend(query.categories.iter().map(|category| {
                        Value::Text(
                            match category {
                                mypikpak_domain::drive::EntryCategory::Folder => "folder",
                                mypikpak_domain::drive::EntryCategory::Video => "video",
                                mypikpak_domain::drive::EntryCategory::Image => "image",
                                mypikpak_domain::drive::EntryCategory::Audio => "audio",
                                mypikpak_domain::drive::EntryCategory::Doc => "doc",
                                mypikpak_domain::drive::EntryCategory::Archive => "archive",
                                mypikpak_domain::drive::EntryCategory::Other => "other",
                            }
                            .into(),
                        )
                    }));
                    let placeholders = (first..first + query.categories.len())
                        .map(|index| format!("?{index}"))
                        .collect::<Vec<_>>()
                        .join(",");
                    format!(" AND e.category IN ({placeholders})")
                };
                let sql = match &query.scope {
                    DuplicateScope::All => {
                        build_all_duplicates_sql(min_parameter, &category_filter)
                    }
                    DuplicateScope::Folder {
                        recursive: true, ..
                    } => {
                        let single_pass = force_single_pass
                            .unwrap_or(files > RECURSIVE_FOLDER_SINGLE_PASS_THRESHOLD);
                        if single_pass {
                            build_large_recursive_folder_duplicates_sql(
                                scope_param.unwrap_or(3),
                                min_parameter,
                                &category_filter,
                            )
                        } else {
                            build_recursive_folder_duplicates_sql(
                                scope_param.unwrap_or(3),
                                min_parameter,
                                &category_filter,
                            )
                        }
                    }
                    DuplicateScope::Folder {
                        recursive: false, ..
                    } => build_direct_folder_duplicates_sql(
                        scope_param.unwrap_or(3),
                        min_parameter,
                        &category_filter,
                    ),
                    DuplicateScope::Entries(_) => build_entries_duplicates_sql(
                        scope_param.unwrap_or(3),
                        min_parameter,
                        &category_filter,
                    ),
                };
                let mut statement = conn
                    .prepare(&sql)
                    .map_err(|error| map_sql_error(error, &cancel))?;
                let mut rows = statement
                    .query(params_from_iter(values.iter()))
                    .map_err(|error| map_sql_error(error, &cancel))?;
                let mut result_groups: Vec<DuplicateGroup> = Vec::new();
                while let Some(row) = rows.next().map_err(|error| map_sql_error(error, &cancel))? {
                    let hash = row
                        .get_ref(3)
                        .map_err(|error| map_sql_error(error, &cancel))?
                        .as_str()
                        .map_err(|error| map_sql_error(error.into(), &cancel))?;
                    let size_bytes = row
                        .get::<_, i64>(4)
                        .map_err(|error| map_sql_error(error, &cancel))?
                        .max(0) as u64;
                    let entries_count = row
                        .get::<_, i64>(5)
                        .map_err(|error| map_sql_error(error, &cancel))?
                        .max(0) as usize;
                    if result_groups.last().is_none_or(|group| {
                        group.content_hash != hash || group.size_bytes != size_bytes
                    }) {
                        if result_groups
                            .last()
                            .is_some_and(|group| group.entries.len() < 2)
                        {
                            result_groups.pop();
                        }
                        result_groups.push(DuplicateGroup {
                            content_hash: hash.to_owned(),
                            size_bytes,
                            entries: Vec::with_capacity(entries_count),
                        });
                    }
                    let parent_id: Option<String> =
                        row.get(1).map_err(|error| map_sql_error(error, &cancel))?;
                    let Some(group) = result_groups.last_mut() else {
                        return Err(storage_error());
                    };
                    group.entries.push(DuplicateEntry {
                        id: EntryId(row.get(0).map_err(|error| map_sql_error(error, &cancel))?),
                        parent_id: parent_id.map(EntryId),
                        name: row.get(2).map_err(|error| map_sql_error(error, &cancel))?,
                        parent_path: String::new(),
                        modified_at_ms: row
                            .get(6)
                            .map_err(|error| map_sql_error(error, &cancel))?,
                        created_at_ms: row.get(7).map_err(|error| map_sql_error(error, &cancel))?,
                        starred: row
                            .get::<_, i64>(8)
                            .map_err(|error| map_sql_error(error, &cancel))?
                            != 0,
                        in_collections: row
                            .get::<_, i64>(9)
                            .map_err(|error| map_sql_error(error, &cancel))?
                            .max(0) as u32,
                    });
                }
                drop(rows);
                drop(statement);
                if result_groups
                    .last()
                    .is_some_and(|group| group.entries.len() < 2)
                {
                    result_groups.pop();
                }

                if cancel.is_cancelled() {
                    return Err(DomainError::Cancelled);
                }

                let mut folder_parents = result_groups
                    .iter()
                    .flat_map(|group| &group.entries)
                    .filter_map(|entry| {
                        entry
                            .parent_id
                            .as_ref()
                            .map(|id| id.0.as_str())
                            .filter(|id| !id.is_empty())
                            .map(str::to_owned)
                    })
                    .collect::<Vec<_>>();
                folder_parents.sort();
                folder_parents.dedup();
                let parent_path_map = if folder_parents.is_empty() {
                    HashMap::new()
                } else {
                    let distinct_options =
                        folder_parents.iter().cloned().map(Some).collect::<Vec<_>>();
                    let labels =
                        resolve_location_labels(conn, &account, generation, &distinct_options)
                            .map_err(|error| {
                                if cancel.is_cancelled() {
                                    DomainError::Cancelled
                                } else {
                                    error
                                }
                            })?;
                    let mut map = HashMap::with_capacity(folder_parents.len());
                    for (parent_id, (label, _)) in folder_parents.iter().zip(labels) {
                        let parent_path = label
                            .strip_prefix("全部文件/")
                            .unwrap_or_default()
                            .split('/')
                            .collect::<Vec<_>>()
                            .join(" / ");
                        map.insert(parent_id.as_str(), parent_path);
                    }
                    map
                };
                if !parent_path_map.is_empty() {
                    for entry in result_groups
                        .iter_mut()
                        .flat_map(|group| &mut group.entries)
                    {
                        if let Some(parent_id) = entry.parent_id.as_ref()
                            && let Some(path) = parent_path_map.get(parent_id.0.as_str())
                        {
                            entry.parent_path.clone_from(path);
                        }
                    }
                }
                let folders =
                    load_duplicate_folders(conn, &account, generation, &folder_parents, &cancel)?;
                if cancel.is_cancelled() {
                    return Err(DomainError::Cancelled);
                }

                for group in &mut result_groups {
                    group.entries.sort_by(|left, right| {
                        (left.created_at_ms.is_none(), left.created_at_ms, &left.id.0).cmp(&(
                            right.created_at_ms.is_none(),
                            right.created_at_ms,
                            &right.id.0,
                        ))
                    });
                }
                result_groups.sort_by(|left, right| {
                    let left_freed =
                        left.size_bytes as u128 * left.entries.len().saturating_sub(1) as u128;
                    let right_freed =
                        right.size_bytes as u128 * right.entries.len().saturating_sub(1) as u128;
                    right_freed
                        .cmp(&left_freed)
                        .then_with(|| left.content_hash.cmp(&right.content_hash))
                });
                Ok(DuplicateResult {
                    generation: Some(generation),
                    coverage: DuplicateCoverage {
                        files: files.max(0) as u64,
                        files_with_hash: files_with_hash.max(0) as u64,
                        building,
                    },
                    groups: result_groups,
                    folders,
                })
            }))
        })
        .map_err(|_| storage_error())?
    }
}

fn query_coverage(
    conn: &rusqlite::Connection,
    scope: &DuplicateScope,
    values: &[Value],
    scope_param: Option<usize>,
    cancel: &CancelFlag,
) -> Result<(i64, i64), DomainError> {
    let sql = match scope {
        DuplicateScope::All => "SELECT
               (SELECT COUNT(*) FROM search_index_entries INDEXED BY idx_search_entries_files
                WHERE account_scope=?1 AND generation=?2 AND entry_kind='file'),
               (SELECT COUNT(*) FROM search_index_entries
                WHERE account_scope=?1 AND generation=?2 AND entry_kind='file'
                  AND content_hash IS NOT NULL)"
            .to_owned(),
        DuplicateScope::Folder {
            recursive: true, ..
        } => {
            let folder_param = scope_param.unwrap_or(3);
            let folders_cte = recursive_folders_cte(folder_param);
            format!(
                "WITH RECURSIVE {folders_cte}
                 SELECT
                   COUNT(*),
                   COALESCE(SUM(CASE WHEN e.content_hash IS NOT NULL THEN 1 ELSE 0 END), 0)
                 FROM (SELECT DISTINCT id FROM folders) f
                 CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_parent
                 WHERE e.account_scope=?1 AND e.generation=?2 AND e.parent_id=f.id AND e.entry_kind='file'"
            )
        }
        DuplicateScope::Folder {
            recursive: false, ..
        } => {
            let folder_param = scope_param.unwrap_or(3);
            format!(
                "SELECT
                   COUNT(*),
                   COALESCE(SUM(CASE WHEN e.content_hash IS NOT NULL THEN 1 ELSE 0 END), 0)
                 FROM search_index_entries e INDEXED BY idx_search_entries_parent
                 WHERE e.account_scope=?1 AND e.generation=?2 AND e.parent_id=?{folder_param} AND e.entry_kind='file'"
            )
        }
        DuplicateScope::Entries(_) => {
            let entries_param = scope_param.unwrap_or(3);
            format!(
                "SELECT
                   COUNT(*),
                   COALESCE(SUM(CASE WHEN e.content_hash IS NOT NULL THEN 1 ELSE 0 END), 0)
                 FROM (SELECT DISTINCT value AS id FROM json_each(?{entries_param})) p
                 CROSS JOIN search_index_entries e INDEXED BY sqlite_autoindex_search_index_entries_1
                 WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_id=p.id AND e.entry_kind='file'"
            )
        }
    };
    conn.query_row(&sql, params_from_iter(values.iter()), |row| {
        Ok((row.get(0)?, row.get(1)?))
    })
    .map_err(|error| map_sql_error(error, cancel))
}

// reuse-ignore: statement text for groups of equal fingerprints; no facet or row mapping
fn build_all_duplicates_sql(min_parameter: usize, category_filter: &str) -> String {
    let sql = format!(
        "WITH duplicate_groups AS (
                   SELECT e.content_hash,e.size_bytes
                       ,COUNT(*) AS entries_count
                   FROM search_index_entries e INDEXED BY idx_search_entries_content_hash
                   WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
                     AND e.content_hash IS NOT NULL AND e.size_bytes>0
                     AND e.size_bytes>=?{min_parameter}{category_filter}
                   GROUP BY e.content_hash,e.size_bytes HAVING COUNT(*)>1
                 ), membership_counts AS (
                   SELECT entry_id,COUNT(*) AS memberships FROM local_collection_items
                   WHERE account_scope=?1 GROUP BY entry_id
                 )
                 SELECT e.entry_id,e.parent_id,e.display_name,g.content_hash,g.size_bytes,g.entries_count,
                        e.modified_at,e.created_at,e.starred,COALESCE(mc.memberships,0)
                 FROM duplicate_groups g
                 CROSS JOIN search_index_entries e
                 LEFT JOIN membership_counts mc ON mc.entry_id=e.entry_id"
    );
    format!(
        "{sql} WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
                   AND e.content_hash=g.content_hash AND e.size_bytes=g.size_bytes
                   {category_filter}
                 ORDER BY g.content_hash, g.size_bytes"
    )
}

fn recursive_folders_cte(folder_parameter: usize) -> String {
    format!(
        "folders(id,depth) AS (
           SELECT ?{folder_parameter},0
           UNION
           SELECT e.entry_id,f.depth+1 FROM folders f
           CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_folder
           WHERE e.account_scope=?1 AND e.generation=?2 AND e.parent_id=f.id
             AND e.entry_kind='folder' AND f.depth<63
         )"
    )
}

// reuse-ignore: the same groups inside a folder tree; each scope needs its own access path
fn build_recursive_folder_duplicates_sql(
    folder_parameter: usize,
    min_parameter: usize,
    category_filter: &str,
) -> String {
    let folders_cte = recursive_folders_cte(folder_parameter);
    format!(
        "WITH RECURSIVE {folders_cte}, duplicate_groups AS (
           SELECT e.content_hash,e.size_bytes,COUNT(*) AS entries_count
           FROM (SELECT DISTINCT id FROM folders) f
           CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_parent
           WHERE e.account_scope=?1 AND e.generation=?2 AND e.parent_id=f.id AND e.entry_kind='file'
             AND e.content_hash IS NOT NULL AND e.size_bytes>0
             AND e.size_bytes>=?{min_parameter}{category_filter}
           GROUP BY e.content_hash,e.size_bytes HAVING COUNT(*)>1
         ), membership_counts AS (
           SELECT entry_id,COUNT(*) AS memberships FROM local_collection_items
           WHERE account_scope=?1 GROUP BY entry_id
         )
         SELECT e.entry_id,e.parent_id,e.display_name,g.content_hash,g.size_bytes,g.entries_count,
                e.modified_at,e.created_at,e.starred,COALESCE(mc.memberships,0)
         FROM duplicate_groups g
         CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_content_hash_rows
         LEFT JOIN membership_counts mc ON mc.entry_id=e.entry_id
         WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
           AND e.content_hash=g.content_hash AND e.size_bytes=g.size_bytes
           AND e.parent_id IN (SELECT id FROM folders){category_filter}
         ORDER BY g.content_hash, g.size_bytes"
    )
}

// reuse-ignore: one ordered read for a very large folder tree (LC-129 R1b)
fn build_large_recursive_folder_duplicates_sql(
    folder_parameter: usize,
    min_parameter: usize,
    category_filter: &str,
) -> String {
    let folders_cte = recursive_folders_cte(folder_parameter);
    format!(
        "WITH RECURSIVE {folders_cte}, membership_counts AS (
           SELECT entry_id,COUNT(*) AS memberships FROM local_collection_items
           WHERE account_scope=?1 GROUP BY entry_id
         )
         SELECT e.entry_id,e.parent_id,e.display_name,e.content_hash,e.size_bytes,0,
                e.modified_at,e.created_at,e.starred,COALESCE(mc.memberships,0)
         FROM search_index_entries e INDEXED BY idx_search_entries_content_hash_rows
         LEFT JOIN membership_counts mc ON mc.entry_id=e.entry_id
         WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
           AND e.content_hash IS NOT NULL AND e.size_bytes>0
           AND e.size_bytes>=?{min_parameter}{category_filter}
           AND e.parent_id IN (SELECT id FROM folders)
         ORDER BY e.content_hash, e.size_bytes"
    )
}

// reuse-ignore: the same groups among the direct children of a folder
fn build_direct_folder_duplicates_sql(
    folder_parameter: usize,
    min_parameter: usize,
    category_filter: &str,
) -> String {
    format!(
        "WITH duplicate_groups AS (
           SELECT e.content_hash,e.size_bytes,COUNT(*) AS entries_count
           FROM search_index_entries e INDEXED BY idx_search_entries_parent
           WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
             AND e.parent_id=?{folder_parameter}
             AND e.content_hash IS NOT NULL AND e.size_bytes>0
             AND e.size_bytes>=?{min_parameter}{category_filter}
           GROUP BY e.content_hash,e.size_bytes HAVING COUNT(*)>1
         ), membership_counts AS (
           SELECT entry_id,COUNT(*) AS memberships FROM local_collection_items
           WHERE account_scope=?1 GROUP BY entry_id
         )
         SELECT e.entry_id,e.parent_id,e.display_name,g.content_hash,g.size_bytes,g.entries_count,
                e.modified_at,e.created_at,e.starred,COALESCE(mc.memberships,0)
         FROM duplicate_groups g
         CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_content_hash
         LEFT JOIN membership_counts mc ON mc.entry_id=e.entry_id
         WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
           AND e.parent_id=?{folder_parameter}
           AND e.content_hash=g.content_hash AND e.size_bytes=g.size_bytes{category_filter}
         ORDER BY g.content_hash, g.size_bytes"
    )
}

// reuse-ignore: the same groups among chosen entries
fn build_entries_duplicates_sql(
    entries_parameter: usize,
    min_parameter: usize,
    category_filter: &str,
) -> String {
    format!(
        "WITH scope(id) AS (
           SELECT DISTINCT value FROM json_each(?{entries_parameter})
         ), duplicate_groups AS (
           SELECT e.content_hash,e.size_bytes,COUNT(*) AS entries_count
           FROM scope s
           CROSS JOIN search_index_entries e INDEXED BY sqlite_autoindex_search_index_entries_1
           WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
             AND e.entry_id=s.id
             AND e.content_hash IS NOT NULL AND e.size_bytes>0
             AND e.size_bytes>=?{min_parameter}{category_filter}
           GROUP BY e.content_hash,e.size_bytes HAVING COUNT(*)>1
         ), membership_counts AS (
           SELECT entry_id,COUNT(*) AS memberships FROM local_collection_items
           WHERE account_scope=?1 GROUP BY entry_id
         )
         SELECT e.entry_id,e.parent_id,e.display_name,g.content_hash,g.size_bytes,g.entries_count,
                e.modified_at,e.created_at,e.starred,COALESCE(mc.memberships,0)
         FROM duplicate_groups g
         CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_content_hash
         LEFT JOIN membership_counts mc ON mc.entry_id=e.entry_id
         WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='file'
           AND e.content_hash=g.content_hash AND e.size_bytes=g.size_bytes
           AND e.entry_id IN (SELECT id FROM scope){category_filter}
         ORDER BY g.content_hash, g.size_bytes"
    )
}

fn load_duplicate_folders(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    parent_ids: &[String],
    cancel: &CancelFlag,
) -> Result<Vec<DuplicateFolder>, DomainError> {
    if parent_ids.is_empty() {
        return Ok(Vec::new());
    }
    let encoded_parents = json_array(parent_ids.iter().map(String::as_str));
    let mut statement = conn
        .prepare(DUPLICATE_FOLDER_WALK_SQL)
        .map_err(|error| map_sql_error(error, cancel))?;
    let mut rows = statement
        .query(params![account, generation, encoded_parents])
        .map_err(|error| map_sql_error(error, cancel))?;
    let mut folders = Vec::new();
    let mut indexes = HashMap::new();
    while let Some(row) = rows.next().map_err(|error| map_sql_error(error, cancel))? {
        let id = row
            .get::<_, String>(0)
            .map_err(|error| map_sql_error(error, cancel))?;
        indexes.insert(id.clone(), folders.len());
        folders.push(DuplicateFolder {
            id: EntryId(id),
            parent_id: row
                .get::<_, Option<String>>(1)
                .map_err(|error| map_sql_error(error, cancel))?
                .map(EntryId),
            is_work: row
                .get::<_, i64>(2)
                .map_err(|error| map_sql_error(error, cancel))?
                != 0,
            single_file: false,
        });
    }
    drop(rows);
    drop(statement);

    if cancel.is_cancelled() {
        return Err(DomainError::Cancelled);
    }

    let folder_ids = folders
        .iter()
        .map(|folder| folder.id.0.as_str())
        .collect::<Vec<_>>();
    let encoded_folders = json_array(folder_ids.iter().copied());
    let mut statement = conn
        .prepare(DUPLICATE_FOLDER_SINGLE_SQL)
        .map_err(|error| map_sql_error(error, cancel))?;
    let mut rows = statement
        .query(params![account, generation, encoded_folders])
        .map_err(|error| map_sql_error(error, cancel))?;
    while let Some(row) = rows.next().map_err(|error| map_sql_error(error, cancel))? {
        let id = row
            .get::<_, String>(0)
            .map_err(|error| map_sql_error(error, cancel))?;
        let single_file = row
            .get::<_, i64>(1)
            .map_err(|error| map_sql_error(error, cancel))?
            != 0;
        if let Some(index) = indexes.get(&id) {
            folders[*index].single_file = single_file;
        }
    }
    Ok(folders)
}

impl DuplicatesStore for SqliteTransferStore {
    fn duplicates(
        &self,
        account: &str,
        query: &DuplicateQuery,
        cancel: &CancelFlag,
    ) -> Result<DuplicateResult, DomainError> {
        self.store_duplicates(account, query, cancel)
    }
}

fn json_string(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len() + 2);
    encoded.push('"');
    for character in value.chars() {
        match character {
            '"' => encoded.push_str("\\\""),
            '\\' => encoded.push_str("\\\\"),
            '\u{08}' => encoded.push_str("\\b"),
            '\u{0c}' => encoded.push_str("\\f"),
            '\n' => encoded.push_str("\\n"),
            '\r' => encoded.push_str("\\r"),
            '\t' => encoded.push_str("\\t"),
            control if control.is_control() => {
                encoded.push_str(&format!("\\u{:04x}", control as u32))
            }
            other => encoded.push(other),
        }
    }
    encoded.push('"');
    encoded
}

fn json_array<'a>(values: impl IntoIterator<Item = &'a str>) -> String {
    let encoded = values
        .into_iter()
        .map(json_string)
        .collect::<Vec<_>>()
        .join(",");
    format!("[{encoded}]")
}

use std::collections::{HashMap, HashSet};

use mypikpak_core::library::{SyncStats, discovery_diff, extract_code, parent_refresh};
use mypikpak_domain::{
    error::DomainError,
    library::{LibraryRoot, LibraryWork, WorkState},
    limits,
};
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter, types::Value};

use super::works;
use crate::store::SqliteTransferStore;

/// Rows the LIB-B02 diff decided to change; written in ≤ 500-row batches.
pub(super) struct SyncPlan {
    pub(super) inserts: Vec<LibraryWork>,
    pub(super) updates: Vec<LibraryWork>,
    /// (folder_id, current parent when the folder entry was seen)
    pub(super) outside: Vec<(String, Option<String>)>,
    pub(super) missing: Vec<String>,
    /// Works whose only change is the recorded original parent (LIB-B02).
    pub(super) parent_refresh: Vec<(String, Option<String>)>,
}

impl SyncPlan {
    pub(super) fn writes_hint(&self) -> usize {
        self.inserts.len()
            + self.updates.len()
            + self.outside.len()
            + self.missing.len()
            + self.parent_refresh.len()
    }
}

/// One folder of the active generation that mattered to this sync.
#[derive(Default)]
struct ObservedFolder {
    parent_id: Option<String>,
    display_name: String,
    top_video_name: Option<String>,
    has_direct_video: bool,
    coverage_complete: bool,
    /// The library root whose subtree contains this folder, once resolved.
    root_id: Option<String>,
    /// False while the ancestor chain is not fully visible in the index; no
    /// outside/missing decision may be taken until it resolves (LIB-B02 unknown).
    root_resolved: bool,
    /// False for chain folders fetched only to walk parents; they are never
    /// inserted as works by a patch sync.
    in_scope: bool,
}

const ACTIVE_GENERATION_SQL: &str =
    "SELECT generation FROM search_index_generations WHERE account_scope=?1 AND state='active'";

const ROOT_TREE_SQL: &str = "WITH RECURSIVE tree(id,parent_id,depth) AS (SELECT ?2,NULL,0 UNION ALL SELECT e.entry_id,e.parent_id,t.depth+1 FROM tree t CROSS JOIN search_index_entries e ON e.parent_id=t.id WHERE e.account_scope=?1 AND e.generation=?3 AND e.entry_kind='folder' AND t.depth<?4) SELECT id,parent_id,depth FROM tree";

const FOLDER_NAMES_SQL: &str = "SELECT entry_id,display_name FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND entry_kind='folder' AND entry_id IN (__IDS__)";
const ROOT_VIDEO_CHILDREN_SQL: &str = "SELECT parent_id,display_name,COALESCE(size_bytes,0),entry_id FROM search_index_entries INDEXED BY idx_search_entries_preview WHERE account_scope=?1 AND generation=?2 AND entry_kind='file' AND category IN ('image','video') AND category='video' AND parent_id IN (__IDS__) ORDER BY parent_id";
const ROOT_COVERED_PARENTS_SQL: &str = "SELECT parent_id FROM search_folder_coverage WHERE account_scope=?1 AND generation=?2 AND complete=1 AND parent_id IN (__IDS__)";

const FOLDER_ROWS_SQL: &str = "SELECT e.entry_id,e.parent_id,e.display_name,EXISTS(SELECT 1 FROM search_index_entries v WHERE v.account_scope=e.account_scope AND v.generation=e.generation AND v.parent_id=e.entry_id AND v.category='video'),EXISTS(SELECT 1 FROM search_folder_coverage cv WHERE cv.account_scope=e.account_scope AND cv.generation=e.generation AND cv.parent_id=e.entry_id AND cv.complete=1),(SELECT v.display_name FROM search_index_entries v WHERE v.account_scope=e.account_scope AND v.generation=e.generation AND v.parent_id=e.entry_id AND v.category='video' ORDER BY COALESCE(v.size_bytes,0) DESC,v.entry_id LIMIT 1) FROM search_index_entries e WHERE e.account_scope=?1 AND e.generation=?2 AND e.entry_kind='folder' AND e.entry_id IN (__IDS__)";

const CHILD_FOLDERS_SQL: &str = "SELECT entry_id FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND entry_kind='folder' AND parent_id IN (__IDS__)";

const PARENT_ROWS_SQL: &str = "SELECT entry_id,parent_id FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND entry_kind='folder' AND entry_id IN (__IDS__)";

const COVERED_PARENTS_SQL: &str = "SELECT cov.parent_id FROM search_folder_coverage cov JOIN search_index_entries e ON e.account_scope=cov.account_scope AND e.generation=cov.generation AND e.entry_id=cov.parent_id AND e.entry_kind='folder' WHERE cov.account_scope=?1 AND cov.generation=?2 AND cov.complete=1 AND cov.parent_id IN (__IDS__)";

fn placeholders(count: usize) -> String {
    std::iter::repeat_n("?", count)
        .collect::<Vec<_>>()
        .join(",")
}

fn batch_params(account: &str, generation: i64, ids: &[String]) -> Vec<Value> {
    let mut values = vec![Value::Text(account.to_owned()), Value::Integer(generation)];
    values.extend(ids.iter().cloned().map(Value::Text));
    values
}

pub(super) fn active_generation(
    conn: &Connection,
    account: &str,
) -> Result<Option<i64>, DomainError> {
    conn.query_row(ACTIVE_GENERATION_SQL, [account], |row| row.get(0))
        .optional()
        .map_err(|_| DomainError::StorageFailed)
}

/// Names of these folders in one index generation, read by primary key.
pub(super) fn folder_names(
    conn: &Connection,
    account: &str,
    generation: i64,
    ids: &[String],
) -> Result<HashMap<String, String>, DomainError> {
    let mut names = HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(limits::LIBRARY_DISCOVERY_BATCH_ROWS) {
        let sql = FOLDER_NAMES_SQL.replace("__IDS__", &placeholders(chunk.len()));
        let values = batch_params(account, generation, chunk);
        names.extend(super::query_rows(conn, &sql, &values, |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?);
    }
    Ok(names)
}

fn folder_row(row: &Row<'_>) -> rusqlite::Result<ObservedFolder> {
    Ok(ObservedFolder {
        parent_id: row.get(1)?,
        display_name: row.get(2)?,
        has_direct_video: row.get(3)?,
        coverage_complete: row.get(4)?,
        top_video_name: row.get(5)?,
        ..ObservedFolder::default()
    })
}

/// Fetch folder rows for `ids` into the observed map (batches of
/// `LIBRARY_DISCOVERY_BATCH_ROWS`).
fn observe_folders(
    conn: &Connection,
    account: &str,
    generation: i64,
    ids: &[String],
    folders: &mut HashMap<String, ObservedFolder>,
) -> Result<(), DomainError> {
    for chunk in ids.chunks(limits::LIBRARY_DISCOVERY_BATCH_ROWS) {
        if chunk.is_empty() {
            continue;
        }
        let sql = FOLDER_ROWS_SQL.replace("__IDS__", &placeholders(chunk.len()));
        let values = batch_params(account, generation, chunk);
        let mut stmt = conn.prepare(&sql).map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params_from_iter(values.iter()), |row| {
                Ok((row.get::<_, String>(0)?, folder_row(row)?))
            })
            .map_err(|_| DomainError::StorageFailed)?;
        for row in rows {
            let (entry_id, mut folder) = row.map_err(|_| DomainError::StorageFailed)?;
            folder.in_scope = true;
            folders.insert(entry_id, folder);
        }
    }
    Ok(())
}

/// Seed the map with the whole root subtree (full sync, LIB-B02 ①/②).
fn scan_root_subtree(
    conn: &Connection,
    account: &str,
    generation: i64,
    root: &str,
    folders: &mut HashMap<String, ObservedFolder>,
) -> Result<(), DomainError> {
    let mut stmt = conn
        .prepare(ROOT_TREE_SQL)
        .map_err(|_| DomainError::StorageFailed)?;
    let values = [
        Value::Text(account.to_owned()),
        Value::Text(root.to_owned()),
        Value::Integer(generation),
        Value::Integer(limits::LIBRARY_DISCOVERY_MAX_DEPTH + 1),
    ];
    let rows = stmt
        .query_map(params_from_iter(values.iter()), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|_| DomainError::StorageFailed)?;
    let tree = rows
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| DomainError::StorageFailed)?;
    drop(stmt);
    let ids = tree.iter().map(|row| row.0.clone()).collect::<Vec<_>>();
    let mut names = folder_names(conn, account, generation, &ids)?;
    let mut video_by_parent: HashMap<String, (i64, String, String)> = HashMap::new();
    let mut covered = HashSet::new();
    for chunk in ids.chunks(limits::LIBRARY_DISCOVERY_BATCH_ROWS) {
        if chunk.is_empty() {
            continue;
        }
        let marks = placeholders(chunk.len());
        let params = batch_params(account, generation, chunk);
        let video_sql = ROOT_VIDEO_CHILDREN_SQL.replace("__IDS__", &marks);
        let mut stmt = conn
            .prepare(&video_sql)
            .map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params_from_iter(params.iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|_| DomainError::StorageFailed)?;
        for row in rows {
            let (parent, name, size, entry_id) = row.map_err(|_| DomainError::StorageFailed)?;
            let candidate = (size, name, entry_id);
            let replace = video_by_parent.get(&parent).is_none_or(|current| {
                candidate.0 > current.0 || (candidate.0 == current.0 && candidate.2 < current.2)
            });
            if replace {
                video_by_parent.insert(parent, candidate);
            }
        }
        let coverage_sql = ROOT_COVERED_PARENTS_SQL.replace("__IDS__", &marks);
        let mut stmt = conn
            .prepare(&coverage_sql)
            .map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params_from_iter(params.iter()), |row| {
                row.get::<_, String>(0)
            })
            .map_err(|_| DomainError::StorageFailed)?;
        for row in rows {
            covered.insert(row.map_err(|_| DomainError::StorageFailed)?);
        }
    }
    for (entry_id, parent_id, _) in tree {
        let Some(display_name) = names.remove(&entry_id) else {
            continue;
        };
        let top_video_name = video_by_parent.remove(&entry_id).map(|(_, name, _)| name);
        let mut folder = ObservedFolder {
            parent_id,
            display_name,
            has_direct_video: top_video_name.is_some(),
            top_video_name,
            coverage_complete: covered.contains(&entry_id),
            ..ObservedFolder::default()
        };
        folder.root_id = Some(root.to_owned());
        folder.root_resolved = true;
        folder.in_scope = true;
        folders.insert(entry_id, folder);
    }
    Ok(())
}

/// Direct folder children of `parents` (patch mode).
fn direct_children(
    conn: &Connection,
    account: &str,
    generation: i64,
    parents: &HashSet<String>,
) -> Result<HashSet<String>, DomainError> {
    let ids: Vec<String> = parents.iter().cloned().collect();
    let mut children = HashSet::new();
    for chunk in ids.chunks(limits::LIBRARY_DISCOVERY_BATCH_ROWS) {
        let sql = CHILD_FOLDERS_SQL.replace("__IDS__", &placeholders(chunk.len()));
        let values = batch_params(account, generation, chunk);
        let mut stmt = conn.prepare(&sql).map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params_from_iter(values.iter()), |row| {
                row.get::<_, String>(0)
            })
            .map_err(|_| DomainError::StorageFailed)?;
        for row in rows {
            children.insert(row.map_err(|_| DomainError::StorageFailed)?);
        }
    }
    Ok(children)
}

/// Fetch parent rows until every unresolved folder's chain is visible in the
/// index or a gap (absent parent entry) is confirmed.
fn fetch_missing_parents(
    conn: &Connection,
    account: &str,
    generation: i64,
    folders: &mut HashMap<String, ObservedFolder>,
) -> Result<(), DomainError> {
    let mut absent: HashSet<String> = HashSet::new();
    for _ in 0..limits::LIBRARY_DISCOVERY_MAX_CHAIN_ROUNDS {
        let mut frontier: Vec<String> = folders
            .values()
            .filter(|folder| !folder.root_resolved)
            .filter_map(|folder| folder.parent_id.clone())
            .filter(|parent| !folders.contains_key(parent) && !absent.contains(parent))
            .collect();
        frontier.sort();
        frontier.dedup();
        if frontier.is_empty() {
            break;
        }
        for chunk in frontier.chunks(limits::LIBRARY_DISCOVERY_BATCH_ROWS) {
            let sql = PARENT_ROWS_SQL.replace("__IDS__", &placeholders(chunk.len()));
            let values = batch_params(account, generation, chunk);
            let mut stmt = conn.prepare(&sql).map_err(|_| DomainError::StorageFailed)?;
            let rows = stmt
                .query_map(params_from_iter(values.iter()), |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                })
                .map_err(|_| DomainError::StorageFailed)?;
            for row in rows {
                let (entry_id, parent_id) = row.map_err(|_| DomainError::StorageFailed)?;
                folders.entry(entry_id).or_insert(ObservedFolder {
                    parent_id,
                    ..ObservedFolder::default()
                });
            }
        }
        for id in &frontier {
            if !folders.contains_key(id) {
                absent.insert(id.clone());
            }
        }
    }
    Ok(())
}

/// Assign each unresolved folder the library root on its parent chain.
/// A chain ending in a NULL parent is resolved as "no library root"; a chain
/// with an index gap stays unresolved so the decision stays conservative.
fn assign_roots(folders: &mut HashMap<String, ObservedFolder>, root_ids: &HashSet<String>) {
    let ids: Vec<String> = folders.keys().cloned().collect();
    for folder_id in ids {
        let Some(first) = folders.get(&folder_id) else {
            continue;
        };
        if first.root_resolved {
            continue;
        }
        if root_ids.contains(&folder_id) {
            let Some(folder) = folders.get_mut(&folder_id) else {
                continue;
            };
            folder.root_id = Some(folder_id.clone());
            folder.root_resolved = true;
            continue;
        }
        let verdict = walk_to_root(folders, &folder_id, root_ids);
        let Some(folder) = folders.get_mut(&folder_id) else {
            continue;
        };
        if let Some(resolved) = verdict {
            folder.root_id = resolved;
            folder.root_resolved = true;
        }
    }
}

/// Walk `folder_id`'s parents; `Some(root)`/`Some(None)` = resolved verdict,
/// `None` = chain gap or cycle, keep unresolved.
fn walk_to_root(
    folders: &HashMap<String, ObservedFolder>,
    folder_id: &str,
    root_ids: &HashSet<String>,
) -> Option<Option<String>> {
    let mut current = folder_id.to_owned();
    for _ in 0..limits::LIBRARY_DISCOVERY_MAX_CHAIN_ROUNDS {
        let folder = folders.get(&current)?;
        let Some(parent) = folder.parent_id.clone() else {
            return Some(None);
        };
        if root_ids.contains(&parent) {
            return Some(Some(parent));
        }
        let parent_folder = folders.get(&parent)?;
        if parent_folder.root_resolved {
            return Some(parent_folder.root_id.clone());
        }
        current = parent;
    }
    None
}

fn discovered_work(folder_id: &str, folder: &ObservedFolder, now: i64) -> LibraryWork {
    let videos = folder
        .top_video_name
        .clone()
        .into_iter()
        .collect::<Vec<_>>();
    let (code, code_kind) = match extract_code(&folder.display_name, &videos) {
        Some(extracted) => (
            Some(extracted.value),
            Some(extracted.kind.as_str().to_owned()),
        ),
        None => (None, None),
    };
    LibraryWork {
        folder_id: folder_id.to_owned(),
        root_id: folder.root_id.clone().unwrap_or_default(),
        state: if code.is_some() {
            WorkState::Unscraped
        } else {
            WorkState::NoCode
        },
        visible: true,
        code,
        code_kind,
        manual_code: None,
        title: None,
        folder_name: None,
        release_date: None,
        discovered_at_ms: now,
        last_parent_id: folder.parent_id.clone(),
        has_nfo: false,
        has_scraped_metadata: false,
        has_subtitle: false,
        subtitle_count: 0,
    }
}

fn build_discovered(folders: &HashMap<String, ObservedFolder>, now: i64) -> Vec<LibraryWork> {
    folders
        .iter()
        .filter(|(_, folder)| {
            folder.in_scope
                && folder.root_resolved
                && folder.root_id.is_some()
                && folder.has_direct_video
        })
        .map(|(folder_id, folder)| discovered_work(folder_id, folder, now))
        .collect()
}

/// LIB-B02 per-work decision sets (the diff itself is the pure core function):
/// - `outside`: the folder entry exists but traces to no root, or sits under
///   a root with complete coverage while holding no direct video;
/// - `missing`: the entry is gone and `last_parent_id` is in the active
///   generation with complete coverage;
/// - otherwise unknown: the work keeps its stored state.
fn decide_sets(
    existing: &[LibraryWork],
    discovered: &HashSet<&str>,
    folders: &HashMap<String, ObservedFolder>,
    covered_parents: &HashSet<String>,
) -> (HashSet<String>, HashSet<String>) {
    let mut outside = HashSet::new();
    let mut missing = HashSet::new();
    for work in existing {
        if discovered.contains(work.folder_id.as_str()) {
            continue;
        }
        match folders.get(&work.folder_id) {
            Some(folder) if folder.root_resolved => {
                let unreachable = folder.root_id.is_none();
                let covered_non_work = folder.root_id.is_some()
                    && !folder.has_direct_video
                    && folder.coverage_complete;
                if unreachable || covered_non_work {
                    outside.insert(work.folder_id.clone());
                }
            }
            None if work
                .last_parent_id
                .as_ref()
                .is_some_and(|parent| covered_parents.contains(parent)) =>
            {
                missing.insert(work.folder_id.clone());
            }
            _ => {}
        }
    }
    (outside, missing)
}

/// `last_parent_id`s of undecided existing works that the active generation
/// still covers completely (LIB-B02 missing precondition).
fn covered_parents(
    conn: &Connection,
    account: &str,
    generation: i64,
    existing: &[LibraryWork],
    folders: &HashMap<String, ObservedFolder>,
    discovered: &HashSet<&str>,
) -> Result<HashSet<String>, DomainError> {
    let mut parents: Vec<String> = existing
        .iter()
        .filter(|work| {
            !discovered.contains(work.folder_id.as_str()) && !folders.contains_key(&work.folder_id)
        })
        .filter_map(|work| work.last_parent_id.clone())
        .collect();
    parents.sort();
    parents.dedup();
    let mut covered = HashSet::new();
    for chunk in parents.chunks(limits::LIBRARY_DISCOVERY_BATCH_ROWS) {
        let sql = COVERED_PARENTS_SQL.replace("__IDS__", &placeholders(chunk.len()));
        let values = batch_params(account, generation, chunk);
        let mut stmt = conn.prepare(&sql).map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params_from_iter(values.iter()), |row| {
                row.get::<_, String>(0)
            })
            .map_err(|_| DomainError::StorageFailed)?;
        for row in rows {
            covered.insert(row.map_err(|_| DomainError::StorageFailed)?);
        }
    }
    Ok(covered)
}

fn plan_from(
    existing: &[LibraryWork],
    folders: &HashMap<String, ObservedFolder>,
    covered: &HashSet<String>,
    now: i64,
) -> SyncPlan {
    let discovered = build_discovered(folders, now);
    let discovered_ids: HashSet<&str> = discovered
        .iter()
        .map(|work| work.folder_id.as_str())
        .collect();
    let (outside_ids, missing_ids) = decide_sets(existing, &discovered_ids, folders, covered);
    let diff = discovery_diff(existing, &discovered, &outside_ids, &missing_ids);
    let planned: HashSet<&str> = diff
        .inserted
        .iter()
        .chain(&diff.updated)
        .map(|work| work.folder_id.as_str())
        .chain(diff.outside.iter().map(String::as_str))
        .chain(diff.missing.iter().map(String::as_str))
        .collect();
    let parents: HashMap<String, Option<String>> = folders
        .iter()
        .map(|(id, folder)| (id.clone(), folder.parent_id.clone()))
        .collect();
    let parent_refresh = parent_refresh(existing, &parents)
        .into_iter()
        .filter(|(folder_id, _)| !planned.contains(folder_id.as_str()))
        .collect();
    let outside = diff
        .outside
        .iter()
        .map(|folder_id| {
            let parent = folders
                .get(folder_id)
                .and_then(|folder| folder.parent_id.clone());
            (folder_id.clone(), parent)
        })
        .collect();
    SyncPlan {
        inserts: diff.inserted,
        updates: diff.updated,
        outside,
        missing: diff.missing,
        parent_refresh,
    }
}

/// Patch mode (LIB-B02 ③): the patched parents, their ancestors up to the
/// root, their direct child folders, and stored works keyed to one of those
/// folders. Works are found by their `folder_id`/`last_parent_id` in SQL, so
/// the whole `library_works` table is never loaded (L10).
pub(super) fn affected_targets(
    conn: &Connection,
    account: &str,
    generation: i64,
    parent_ids: &[String],
) -> Result<HashSet<String>, DomainError> {
    let mut chain: HashSet<String> = parent_ids.iter().cloned().collect();
    let parents: Vec<String> = parent_ids.to_vec();
    let mut known: HashMap<String, Option<String>> = HashMap::new();
    observe_parents(conn, account, generation, &parents, &mut known)?;
    let mut frontier: Vec<String> = parents
        .iter()
        .filter_map(|id| known.get(id).and_then(|p| p.clone()))
        .collect();
    for _ in 0..limits::LIBRARY_DISCOVERY_MAX_CHAIN_ROUNDS {
        frontier.sort();
        frontier.dedup();
        frontier.retain(|id| !chain.contains(id));
        if frontier.is_empty() {
            break;
        }
        chain.extend(frontier.iter().cloned());
        let next: Vec<String> = frontier
            .iter()
            .filter_map(|id| known.get(id).and_then(|p| p.clone()))
            .collect();
        observe_parents(conn, account, generation, &next, &mut known)?;
        frontier = next
            .iter()
            .filter_map(|id| known.get(id).and_then(|p| p.clone()))
            .collect();
    }
    let children = direct_children(conn, account, generation, &chain)?;
    let mut targets: HashSet<String> = chain;
    targets.extend(children);
    let scope: Vec<String> = targets.iter().cloned().collect();
    for folder_id in last_parented_in(conn, account, &scope)? {
        targets.insert(folder_id);
    }
    Ok(targets)
}

/// Works whose recorded parent is one of `scope` (L10; `idx_library_works_parent`).
fn last_parented_in(
    conn: &Connection,
    account: &str,
    scope: &[String],
) -> Result<Vec<String>, DomainError> {
    let mut folder_ids = Vec::new();
    for chunk in scope.chunks(limits::LIBRARY_DISCOVERY_BATCH_ROWS) {
        let sql = format!(
            "SELECT folder_id FROM library_works WHERE account_scope=? AND last_parent_id IN ({})",
            placeholders(chunk.len())
        );
        let mut values = vec![Value::Text(account.to_owned())];
        values.extend(chunk.iter().cloned().map(Value::Text));
        let mut stmt = conn.prepare(&sql).map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params_from_iter(values.iter()), |row| {
                row.get::<_, String>(0)
            })
            .map_err(|_| DomainError::StorageFailed)?;
        for row in rows {
            folder_ids.push(row.map_err(|_| DomainError::StorageFailed)?);
        }
    }
    Ok(folder_ids)
}

fn observe_parents(
    conn: &Connection,
    account: &str,
    generation: i64,
    ids: &[String],
    known: &mut HashMap<String, Option<String>>,
) -> Result<(), DomainError> {
    for chunk in ids.chunks(limits::LIBRARY_DISCOVERY_BATCH_ROWS) {
        let missing: Vec<String> = chunk
            .iter()
            .filter(|id| !known.contains_key(*id))
            .cloned()
            .collect();
        if missing.is_empty() {
            continue;
        }
        let sql = PARENT_ROWS_SQL.replace("__IDS__", &placeholders(missing.len()));
        let values = batch_params(account, generation, &missing);
        let rows = super::query_rows(conn, &sql, &values, |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?;
        for (entry_id, parent_id) in rows {
            known.insert(entry_id, parent_id);
        }
        for id in &missing {
            known.entry(id.clone()).or_insert(None);
        }
    }
    Ok(())
}

struct SyncOutcome {
    plan: SyncPlan,
    discovered: u64,
    added: u64,
}

fn sync_snapshot(
    store: &SqliteTransferStore,
    account: &str,
    roots: &[LibraryRoot],
    patch_parents: Option<&[String]>,
    now: i64,
) -> Result<Option<SyncOutcome>, DomainError> {
    let roots = roots.to_vec();
    let parents = patch_parents.map(<[String]>::to_vec);
    let account = account.to_owned();
    store.call_search_read(move |conn| {
        let Some(generation) = active_generation(conn, &account)? else {
            return Ok(None);
        };
        let root_ids: HashSet<String> = roots.iter().map(|root| root.root_id.clone()).collect();
        let mut folders: HashMap<String, ObservedFolder> = HashMap::new();
        let evaluated = match parents.as_deref() {
            None => {
                for root in &roots {
                    scan_root_subtree(conn, &account, generation, &root.root_id, &mut folders)?;
                }
                let existing = works::read_existing(conn, &account, None)?;
                let absent: Vec<String> = existing
                    .iter()
                    .map(|work| work.folder_id.clone())
                    .filter(|id| !folders.contains_key(id))
                    .collect();
                observe_folders(conn, &account, generation, &absent, &mut folders)?;
                existing
            }
            Some(parent_ids) => {
                let targets = affected_targets(conn, &account, generation, parent_ids)?;
                let ids: Vec<String> = targets.iter().cloned().collect();
                observe_folders(conn, &account, generation, &ids, &mut folders)?;
                works::read_existing(conn, &account, Some(&ids))?
            }
        };
        fetch_missing_parents(conn, &account, generation, &mut folders)?;
        assign_roots(&mut folders, &root_ids);
        let discovered = build_discovered(&folders, now);
        let discovered_ids: HashSet<&str> = discovered
            .iter()
            .map(|work| work.folder_id.as_str())
            .collect();
        let covered = covered_parents(
            conn,
            &account,
            generation,
            &evaluated,
            &folders,
            &discovered_ids,
        )?;
        let plan = plan_from(&evaluated, &folders, &covered, now);
        Ok(Some(SyncOutcome {
            discovered: discovered.len() as u64,
            added: plan.inserts.len() as u64,
            plan,
        }))
    })
}

fn sync_roots(
    store: &SqliteTransferStore,
    account: &str,
    patch_parents: Option<&[String]>,
) -> Result<SyncStats, DomainError> {
    let roots = super::roots::roots(store, account)?;
    let now = crate::store::now_ms() as i64;
    let Some(outcome) = sync_snapshot(store, account, &roots, patch_parents, now)? else {
        return Ok(SyncStats::default());
    };
    let rows_written = works::apply_sync_plan(store, account, &outcome.plan, now)?;
    Ok(SyncStats {
        discovered: outcome.discovered,
        added: outcome.added,
        rows_written,
    })
}

pub(super) fn sync_now(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<SyncStats, DomainError> {
    sync_roots(store, account, None)
}

pub(super) fn sync_parents(
    store: &SqliteTransferStore,
    account: &str,
    parent_ids: &[String],
) -> Result<SyncStats, DomainError> {
    if parent_ids.is_empty() {
        return Ok(SyncStats::default());
    }
    sync_roots(store, account, Some(parent_ids))
}

#[cfg(test)]
mod h0_patch_tests {
    use crate::store::SqliteTransferStore;
    use mypikpak_core::library::LibraryStore;
    use mypikpak_domain::library::WorkState;
    use rusqlite::{Connection, params};

    fn setup() -> (tempfile::TempDir, SqliteTransferStore, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite3");
        let store = SqliteTransferStore::open(&path).unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute(
            "INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at) VALUES('a',1,'active','complete',1)",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO library_roots(account_scope,root_id,content_kind,added_at) VALUES('a','root-a','jav',1),('a','root-b','jav',1)",
        )
        .unwrap();
        let mut entry = conn
            .prepare("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category) VALUES('a',1,?1,?2,?1,?1,?3,?4)")
            .unwrap();
        let mut coverage = conn
            .prepare("INSERT INTO search_folder_coverage(account_scope,generation,parent_id,complete) VALUES('a',1,?1,1)")
            .unwrap();
        for root in ["root-a", "root-b"] {
            entry
                .execute(params![root, Option::<String>::None, "folder", "folder"])
                .unwrap();
            coverage.execute([root]).unwrap();
        }
        for (folder, root) in [
            ("a1", "root-a"),
            ("a2", "root-a"),
            ("b1", "root-b"),
            ("b2", "root-b"),
        ] {
            entry
                .execute(params![folder, root, "folder", "folder"])
                .unwrap();
            coverage.execute([folder]).unwrap();
            entry
                .execute(params![format!("{folder}-v"), folder, "file", "video"])
                .unwrap();
        }
        drop(entry);
        drop(coverage);
        (dir, store, conn)
    }

    fn read_work(conn: &Connection, folder: &str) -> (String, bool) {
        conn.query_row(
            "SELECT state,visible FROM library_works WHERE account_scope='a' AND folder_id=?1",
            [folder],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    }

    /// L10: a patch sync loads only the affected works; out-of-scope works are
    /// never read or re-decided, and the in-scope patch settles its own subtree.
    #[test]
    fn h0_l10_patch_sync_scopes_existing_rows() {
        let (_dir, store, conn) = setup();
        let stats = LibraryStore::sync_now(&store, "a").unwrap();
        assert_eq!(stats.discovered, 4);
        conn.execute(
            "DELETE FROM search_index_entries WHERE entry_id IN ('b1','b1-v')",
            [],
        )
        .unwrap();
        let stats = LibraryStore::sync_parents(&store, "a", &["root-a".to_owned()]).unwrap();
        assert_eq!(stats.rows_written, 0);
        assert_eq!(read_work(&conn, "b1"), ("no_code".to_owned(), true));
        let stats = LibraryStore::sync_parents(&store, "a", &["root-b".to_owned()]).unwrap();
        assert_eq!(stats.rows_written, 1);
        assert_eq!(read_work(&conn, "b1"), ("missing".to_owned(), false));
        assert_eq!(read_work(&conn, "a1"), ("no_code".to_owned(), true));
        // The scoped loader reads exactly the requested rows (and their siblings
        // stay out of the patch).
        let scoped =
            super::works::read_existing(&conn, "a", Some(&["a1".to_owned(), "b2".to_owned()]))
                .unwrap();
        let mut ids: Vec<&str> = scoped.iter().map(|work| work.folder_id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, ["a1", "b2"]);
        assert!(scoped.iter().all(|work| work.state == WorkState::NoCode));
        let mut parented = super::last_parented_in(&conn, "a", &["root-a".to_owned()]).unwrap();
        parented.sort();
        assert_eq!(parented, ["a1".to_owned(), "a2".to_owned()]);
    }
}

#[cfg(test)]
mod plan_tests {
    use super::{
        FOLDER_NAMES_SQL, ROOT_COVERED_PARENTS_SQL, ROOT_TREE_SQL, ROOT_VIDEO_CHILDREN_SQL,
    };
    use crate::{migrations, store::library::roots::MERGE_CHILDREN_SQL};
    use rusqlite::{Connection, params};

    fn plan(conn: &Connection, sql: &str, args: &[&dyn rusqlite::ToSql]) -> String {
        conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap_or_else(|error| panic!("{error}: {sql}"))
            .query_map(args, |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("\n")
    }

    /// LIB-B02 access path: the recursive step must walk the tree through
    /// `idx_search_entries_parent` (parent_id bound), never scan the whole
    /// generation per tree row. Production databases carry no sqlite_stat1,
    /// so the fixture runs without ANALYZE, like the 1 M-row index that hung
    /// `library_roots_import` before the CROSS JOIN pinned the join order.
    #[test]
    fn lib_b02_root_tree_walks_parent_index() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
        conn.execute(
            "INSERT INTO search_index_generations(account_scope, generation, state, coverage, started_at) VALUES ('a', 1, 'active', 'complete', 1)",
            [],
        )
        .unwrap();
        let tx = conn.transaction().unwrap();
        {
            let mut stmt = tx
                .prepare("INSERT INTO search_index_entries(account_scope, generation, entry_id, parent_id, display_name, folded_name, entry_kind, category) VALUES ('a', 1, ?1, ?2, ?1, ?1, ?3, ?4)")
                .unwrap();
            stmt.execute(params!["root", None::<String>, "folder", "folder"])
                .unwrap();
            for i in 0..2_000 {
                let folder = format!("w{i}");
                stmt.execute(params![folder, "root", "folder", "folder"])
                    .unwrap();
                for j in 0..5 {
                    stmt.execute(params![format!("{folder}-f{j}"), folder, "file", "video"])
                        .unwrap();
                }
            }
        }
        tx.commit().unwrap();
        let walk = "SEARCH e USING INDEX idx_search_entries_parent (account_scope=? AND generation=? AND parent_id=?)";
        let tree = plan(&conn, ROOT_TREE_SQL, &[&"a", &"root", &1_i64, &9_i64]);
        assert!(tree.contains(walk), "{tree}");
        assert!(!tree.contains("SCAN e"), "{tree}");
        for (sql, args, required) in [
            (
                FOLDER_NAMES_SQL.replace("__IDS__", "?"),
                vec![&"a" as &dyn rusqlite::ToSql, &1_i64, &"root"],
                "sqlite_autoindex_search_index_entries_1",
            ),
            (
                ROOT_VIDEO_CHILDREN_SQL.replace("__IDS__", "?"),
                vec![&"a" as &dyn rusqlite::ToSql, &1_i64, &"root"],
                "idx_search_entries_preview",
            ),
            (
                ROOT_COVERED_PARENTS_SQL.replace("__IDS__", "?"),
                vec![&"a" as &dyn rusqlite::ToSql, &1_i64, &"root"],
                "search_folder_coverage",
            ),
        ] {
            let access = plan(&conn, &sql, &args);
            assert!(access.contains(required), "{access}");
            assert!(!access.contains("SCAN search_index_entries"), "{access}");
        }
        // LC-14: a full works page of names stays on the primary key, before
        // and after `ANALYZE` has told the planner how many folders there are.
        let ids = vec!["w1".to_owned(); 96];
        let names = FOLDER_NAMES_SQL.replace("__IDS__", &super::placeholders(ids.len()));
        let values = super::batch_params("a", 1, &ids);
        let args: Vec<&dyn rusqlite::ToSql> = values.iter().map(|value| value as _).collect();
        let by_key = "SEARCH search_index_entries USING INDEX sqlite_autoindex_search_index_entries_1 (account_scope=? AND generation=? AND entry_id=?)";
        for analyzed in [false, true] {
            if analyzed {
                conn.execute_batch("ANALYZE").unwrap();
            }
            assert_eq!(plan(&conn, &names, &args), by_key, "analyzed={analyzed}");
        }
        conn.execute_batch("DROP TABLE sqlite_stat1").unwrap();
        let merge = plan(&conn, MERGE_CHILDREN_SQL, &[&"a", &"root", &1_i64]);
        assert!(merge.contains(walk), "{merge}");
        assert!(!merge.contains("SCAN e"), "{merge}");
    }
}

use std::collections::{HashMap, HashSet};

use rusqlite::{OptionalExtension, params};

use mypikpak_domain::{error::DomainError, limits};

use super::rows::storage_error;

const ROOT_LABEL: &str = "全部文件";
type NodeEntry = Option<(String, Option<String>)>;

fn lookup_node(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    entry_id: &str,
    cache: &mut HashMap<String, NodeEntry>,
) -> Result<NodeEntry, DomainError> {
    if let Some(cached) = cache.get(entry_id) {
        return Ok(cached.clone());
    }
    let mut statement = conn
        .prepare_cached(
            "SELECT display_name, parent_id FROM search_index_entries
             WHERE account_scope = ?1 AND generation = ?2 AND entry_id = ?3",
        )
        .map_err(|_| storage_error())?;
    let row = statement
        .query_row(params![account, generation, entry_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .optional()
        .map_err(|_| storage_error())?;
    cache.insert(entry_id.to_owned(), row.clone());
    Ok(row)
}

/// Computes `全部文件/...` location labels for one result page by walking
/// `parent_id` chains inside `(account, generation)` with a 64-hop depth cap,
/// cycle protection, and per-page caching (M7-R3).
pub(in crate::store) fn resolve_location_labels(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    parent_ids: &[Option<String>],
) -> Result<Vec<(String, Vec<String>)>, DomainError> {
    let mut node_cache: HashMap<String, NodeEntry> = HashMap::new();
    let mut label_cache: HashMap<String, (String, Vec<String>)> = HashMap::new();
    let mut labels = Vec::with_capacity(parent_ids.len());

    for parent in parent_ids {
        let Some(pid) = parent.as_deref() else {
            labels.push((ROOT_LABEL.to_owned(), Vec::new()));
            continue;
        };
        if let Some(cached) = label_cache.get(pid) {
            labels.push(cached.clone());
            continue;
        }
        let mut segments = Vec::new();
        let mut ancestor_ids = Vec::new();
        let mut visited: HashSet<String> = HashSet::new();
        let mut current = Some(pid.to_owned());
        let mut hit_cycle = false;

        for _ in 0..limits::SEARCH_LOCATION_WALK_DEPTH_CAP {
            let Some(id) = current.take() else {
                break;
            };
            if !visited.insert(id.clone()) {
                hit_cycle = true;
                break;
            }
            ancestor_ids.push(id.clone());
            match lookup_node(conn, account, generation, &id, &mut node_cache)? {
                Some((name, next_parent)) => {
                    segments.push(name);
                    current = next_parent;
                }
                None => {
                    // Broken parent chain: root the partial path at `全部文件`.
                    break;
                }
            }
        }

        segments.reverse();
        ancestor_ids.reverse();
        let mut label = String::from(ROOT_LABEL);
        for segment in segments {
            label.push('/');
            label.push_str(&segment);
        }
        let location = (label, ancestor_ids);
        if !hit_cycle && current.is_none() {
            label_cache.insert(pid.to_owned(), location.clone());
        }
        labels.push(location);
    }

    Ok(labels)
}

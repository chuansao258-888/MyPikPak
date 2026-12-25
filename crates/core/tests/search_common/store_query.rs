use std::cmp::Ordering;
use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::search::IndexedRow;
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    drive_sort::compare_entries,
    error::DomainError,
    search::{SearchFilter, SearchSortKey, SearchSortSpec},
    time::format_rfc3339_utc_ms,
};

use super::store::{MemStore, StoredRow};

pub(super) fn query_page(
    store: &MemStore,
    account: &str,
    generation: i64,
    folded_keyword: &str,
    filter: Option<SearchFilter>,
    after: Option<(i64, &str)>,
    limit: u64,
) -> Result<Vec<IndexedRow>, DomainError> {
    let rows = store.rows.lock().unwrap();
    let account_list = rows.get(account);
    let mut matches: Vec<&StoredRow> = account_list
        .map(|list| {
            list.iter()
                .filter(|stored| stored.generation == generation)
                .filter(|stored| stored.row.folded_name.contains(folded_keyword))
                .filter(|stored| match filter {
                    None => true,
                    Some(SearchFilter::Starred) => stored.row.starred,
                    Some(SearchFilter::Folder) => stored.row.entry_kind == EntryKind::Folder,
                    Some(SearchFilter::Image) => stored.row.category == EntryCategory::Image,
                    Some(SearchFilter::Video) => stored.row.category == EntryCategory::Video,
                    Some(SearchFilter::Audio) => stored.row.category == EntryCategory::Audio,
                    Some(SearchFilter::Shared) => stored.shared,
                    Some(SearchFilter::Uploaded) => stored.uploaded,
                })
                .collect()
        })
        .unwrap_or_default();
    matches.sort_by(|a, b| {
        b.row
            .modified_at_ms
            .unwrap_or(-1)
            .cmp(&a.row.modified_at_ms.unwrap_or(-1))
            .then_with(|| a.row.entry_id.cmp(&b.row.entry_id))
    });
    if let Some((time, id)) = after {
        matches.retain(|stored| {
            let stored_time = stored.row.modified_at_ms.unwrap_or(-1);
            stored_time < time || (stored_time == time && stored.row.entry_id.as_str() > id)
        });
    }
    Ok(matches
        .into_iter()
        .take(limit as usize)
        .map(|stored| {
            let mut row = stored.row.clone();
            let mut segments = Vec::new();
            let mut current = row.parent_id.clone();
            let mut steps = 0;
            while let Some(pid) = current.take() {
                if steps >= 64 {
                    break;
                }
                steps += 1;
                if let Some(parent) = account_list.and_then(|list| {
                    list.iter()
                        .find(|item| item.generation == generation && item.row.entry_id == pid)
                }) {
                    segments.push(parent.row.display_name.clone());
                    row.ancestor_ids.push(pid);
                    current = parent.row.parent_id.clone();
                }
            }
            segments.reverse();
            row.ancestor_ids.reverse();
            row.location_label = if segments.is_empty() {
                "全部文件".to_owned()
            } else {
                format!("全部文件/{}", segments.join("/"))
            };
            row
        })
        .collect())
}

fn row_to_drive_entry(row: &IndexedRow) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(row.entry_id.clone()),
        name: row.display_name.clone(),
        kind: row.entry_kind,
        category: row.category,
        size_bytes: row.size_bytes,
        content_hash: row.content_hash.clone(),
        modified_at: row.modified_at_ms.map(format_rfc3339_utc_ms),
        created_at: None,
        starred: row.starred,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn query_generations_sorted(
    store: &MemStore,
    account: &str,
    generations: &[i64],
    folded_keyword: &str,
    filter: Option<SearchFilter>,
    sort: SearchSortSpec,
    after: Option<&SearchSortKey>,
    limit: u64,
) -> Result<(Vec<IndexedRow>, bool), DomainError> {
    if generations.is_empty() {
        return Ok((Vec::new(), true));
    }
    if sort.is_sql_default() {
        let sql_after = after.map(|k| (k.modified_at_ms.unwrap_or(-1), k.entry_id.as_str()));
        let rows = query_generations(
            store,
            account,
            generations,
            folded_keyword,
            filter,
            sql_after,
            limit,
        )?;
        return Ok((rows, true));
    }
    let mut seen = std::collections::HashSet::new();
    let mut all = Vec::new();
    for &gen_id in generations {
        for row in query_page(
            store,
            account,
            gen_id,
            folded_keyword,
            filter,
            None,
            u64::MAX,
        )? {
            if seen.insert(row.entry_id.clone()) {
                all.push(row);
            }
        }
    }
    all.sort_by(|a, b| {
        compare_entries(
            &row_to_drive_entry(a),
            &row_to_drive_entry(b),
            sort.field,
            sort.direction,
            sort.folders_first,
        )
    });
    if let Some(after_key) = after {
        let after_entry = DriveEntry {
            width: None,
            height: None,
            id: EntryId(after_key.entry_id.clone()),
            name: after_key.name.clone(),
            kind: after_key.kind,
            category: after_key.category,
            size_bytes: after_key.size_bytes,
            content_hash: None,
            modified_at: after_key.modified_at_ms.map(format_rfc3339_utc_ms),
            created_at: None,
            starred: false,
        };
        all.retain(|row| {
            compare_entries(
                &row_to_drive_entry(row),
                &after_entry,
                sort.field,
                sort.direction,
                sort.folders_first,
            ) == Ordering::Greater
        });
    }
    all.truncate(limit as usize);
    Ok((all, true))
}

pub(super) fn query_generations(
    store: &MemStore,
    account: &str,
    generations: &[i64],
    folded_keyword: &str,
    filter: Option<SearchFilter>,
    after: Option<(i64, &str)>,
    limit: u64,
) -> Result<Vec<IndexedRow>, DomainError> {
    let mut seen = std::collections::HashSet::new();
    let mut merged = Vec::new();
    for &gen_id in generations {
        for row in query_page(store, account, gen_id, folded_keyword, filter, after, limit)? {
            if seen.insert(row.entry_id.clone()) {
                merged.push(row);
            }
        }
    }
    merged.sort_by(|a, b| {
        b.modified_at_ms
            .unwrap_or(-1)
            .cmp(&a.modified_at_ms.unwrap_or(-1))
            .then_with(|| a.entry_id.cmp(&b.entry_id))
    });
    merged.truncate(limit as usize);
    Ok(merged)
}

pub(super) fn history_list(
    store: &MemStore,
    account: &str,
    limit: usize,
) -> Result<Vec<(String, i64)>, DomainError> {
    let history = store.history.lock().unwrap();
    Ok(history
        .get(account)
        .map(|list| {
            list.iter()
                .rev()
                .cloned()
                .map(|(_folded, keyword, used)| (keyword, used))
                .take(limit)
                .collect()
        })
        .unwrap_or_default())
}

pub(super) fn history_record(
    store: &MemStore,
    account: &str,
    folded_keyword: &str,
    keyword: &str,
    used_at_ms: i64,
) -> Result<(), DomainError> {
    store.record_calls.fetch_add(1, Relaxed);
    let mut history = store.history.lock().unwrap();
    let list = history.entry(account.to_owned()).or_default();
    list.retain(|(folded, _, _)| folded != folded_keyword);
    list.push((folded_keyword.to_owned(), keyword.to_owned(), used_at_ms));
    Ok(())
}

pub(super) fn history_remove(
    store: &MemStore,
    account: &str,
    folded_keyword: &str,
) -> Result<(), DomainError> {
    let mut history = store.history.lock().unwrap();
    if let Some(list) = history.get_mut(account) {
        list.retain(|(folded, _, _)| folded != folded_keyword);
    }
    Ok(())
}

pub(super) fn history_clear(store: &MemStore, account: &str) -> Result<(), DomainError> {
    store.history.lock().unwrap().remove(account);
    Ok(())
}

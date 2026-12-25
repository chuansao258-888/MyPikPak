use mypikpak_core::search::{GenerationState, IndexPatch, IndexedEntry, IndexedRow, PatchOutcome};
use mypikpak_domain::error::{DomainError, DomainError::StorageFailed};

use super::store::{MemStore, StoredRow};

fn upsert_mem_row(list: &mut Vec<StoredRow>, generation: i64, entry: &IndexedEntry) {
    let prev = list
        .iter()
        .find(|row| row.generation == generation && row.row.entry_id == entry.entry_id)
        .map(|row| (row.shared, row.uploaded));
    list.retain(|row| !(row.generation == generation && row.row.entry_id == entry.entry_id));
    list.push(StoredRow {
        generation,
        shared: entry.shared.unwrap_or_else(|| prev.is_some_and(|p| p.0)),
        uploaded: entry.uploaded.unwrap_or_else(|| prev.is_some_and(|p| p.1)),
        row: IndexedRow {
            width: None,
            height: None,
            entry_id: entry.entry_id.clone(),
            parent_id: entry.parent_id.clone(),
            display_name: entry.display_name.clone(),
            folded_name: entry.folded_name.clone(),
            entry_kind: entry.entry_kind,
            category: entry.category,
            size_bytes: entry.size_bytes,
            content_hash: entry.content_hash.clone(),
            modified_at_ms: entry.modified_at_ms,
            created_at_ms: entry.created_at_ms,
            starred: entry.starred,
            location_label: String::new(),
            ancestor_ids: Vec::new(),
        },
    });
}

pub(super) fn apply_active_patches(
    store: &MemStore,
    account: &str,
    patches: &[IndexPatch],
    new_sync_time: Option<&str>,
) -> Result<PatchOutcome, DomainError> {
    if store
        .fail_next_patch
        .swap(false, std::sync::atomic::Ordering::Relaxed)
    {
        return Err(StorageFailed);
    }
    if let Some(gate) = store.apply_gate.lock().unwrap().take() {
        let _ = gate.entered.send(());
        let _ = gate
            .release
            .recv_timeout(std::time::Duration::from_secs(10));
    }
    store
        .apply_calls
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    store
        .apply_sync_times
        .lock()
        .unwrap()
        .push(new_sync_time.map(str::to_owned));
    let target_gen = store
        .generations
        .lock()
        .unwrap()
        .get(account)
        .and_then(|list| {
            list.iter()
                .find(|g| g.state == GenerationState::Active)
                .or_else(|| {
                    list.iter()
                        .rev()
                        .find(|g| g.state == GenerationState::Building)
                })
                .map(|g| (g.generation, g.state == GenerationState::Active))
        });
    let Some((generation, is_active)) = target_gen else {
        return Ok(PatchOutcome::default());
    };
    let mut rows = store.rows.lock().unwrap();
    let list = rows.entry(account.to_owned()).or_default();
    let mut removed_rows = 0usize;
    for patch in patches {
        match patch {
            IndexPatch::Upsert(entry) => upsert_mem_row(list, generation, entry),
            IndexPatch::Delete(entry_id) => {
                let mut to_delete = vec![entry_id.clone()];
                let mut idx = 0;
                while idx < to_delete.len() {
                    let current = to_delete[idx].clone();
                    for row in list.iter() {
                        if row.generation == generation
                            && row.row.parent_id.as_deref() == Some(current.as_str())
                            && !to_delete.contains(&row.row.entry_id)
                        {
                            to_delete.push(row.row.entry_id.clone());
                        }
                    }
                    idx += 1;
                }
                list.retain(|row| {
                    !(row.generation == generation && to_delete.contains(&row.row.entry_id))
                });
            }
            IndexPatch::Rename {
                entry_id,
                display_name,
                folded_name,
                modified_at_ms,
            } => {
                for row in list.iter_mut() {
                    if row.generation == generation && &row.row.entry_id == entry_id {
                        row.row.display_name = display_name.clone();
                        row.row.folded_name = folded_name.clone();
                        if modified_at_ms.is_some() {
                            row.row.modified_at_ms = *modified_at_ms;
                        }
                    }
                }
            }
            IndexPatch::SetStarred { entry_id, starred } => {
                for row in list.iter_mut() {
                    if row.generation == generation && &row.row.entry_id == entry_id {
                        row.row.starred = *starred;
                    }
                }
            }
            IndexPatch::SetCreatedAt {
                entry_id,
                created_at_ms,
            } => {
                for row in list.iter_mut() {
                    if row.generation == generation && &row.row.entry_id == entry_id {
                        row.row.created_at_ms = Some(*created_at_ms);
                    }
                }
            }
            IndexPatch::Move {
                entry_id,
                parent_id,
                display_name,
                folded_name,
            } => {
                for row in list.iter_mut() {
                    if row.generation == generation && &row.row.entry_id == entry_id {
                        row.row.parent_id = parent_id.clone();
                        if let Some(name) = display_name {
                            row.row.display_name = name.clone();
                        }
                        if let Some(folded) = folded_name {
                            row.row.folded_name = folded.clone();
                        }
                    }
                }
            }
            IndexPatch::ReconcileParent { parent_id, entries } => {
                let keep: std::collections::HashSet<&str> =
                    entries.iter().map(|e| e.entry_id.as_str()).collect();
                let mut removed_ids: std::collections::HashSet<String> = list
                    .iter()
                    .filter(|row| {
                        row.generation == generation
                            && &row.row.parent_id == parent_id
                            && !keep.contains(row.row.entry_id.as_str())
                    })
                    .map(|row| row.row.entry_id.clone())
                    .collect();
                loop {
                    let descendants: Vec<String> = list
                        .iter()
                        .filter(|row| {
                            row.generation == generation
                                && row
                                    .row
                                    .parent_id
                                    .as_ref()
                                    .is_some_and(|id| removed_ids.contains(id))
                                && !removed_ids.contains(&row.row.entry_id)
                        })
                        .map(|row| row.row.entry_id.clone())
                        .collect();
                    if descendants.is_empty() {
                        break;
                    }
                    removed_ids.extend(descendants);
                }
                let before = list.len();
                list.retain(|row| {
                    row.generation != generation || !removed_ids.contains(&row.row.entry_id)
                });
                removed_rows += before - list.len();
                for entry in entries {
                    upsert_mem_row(list, generation, entry);
                }
            }
        }
    }
    if is_active && let Some(ts) = new_sync_time {
        let mut meta = store.sync_meta.lock().unwrap();
        let entry = meta.entry(account.to_owned()).or_insert((None, None));
        entry.0 = Some(ts.to_owned());
    }
    Ok(PatchOutcome {
        applied: true,
        removed_rows,
    })
}

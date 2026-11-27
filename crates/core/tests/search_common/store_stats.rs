use mypikpak_core::search::IndexedRow;
use mypikpak_domain::{drive::FolderStats, error::DomainError};

use super::store::MemStore;

/// Recursive descendant stats over the in-memory index (test double for the
/// SQLite recursive CTE).
pub(super) fn folder_stats(
    store: &MemStore,
    account: &str,
    folder_id: &str,
    max_rows: u64,
) -> Result<Option<FolderStats>, DomainError> {
        let Some(generation) = store.active(account).map(|active| active.generation) else {
            return Ok(None);
        };
        let guard = store.rows.lock().unwrap();
        let rows: Vec<&IndexedRow> = guard
            .get(account)
            .into_iter()
            .flatten()
            .filter(|stored| stored.generation == generation)
            .map(|stored| &stored.row)
            .collect();
        if !rows.iter().any(|row| row.entry_id == folder_id) {
            return Ok(None);
        }
        let mut stack = vec![folder_id.to_owned()];
        let mut seen = std::collections::HashSet::from([folder_id.to_owned()]);
        let mut folder_count = 0u64;
        let mut file_count = 0u64;
        let mut total_size_bytes = 0u64;
        let mut visited = 0u64;
        let mut partial = false;
        while let Some(parent) = stack.pop() {
            for row in rows
                .iter()
                .filter(|row| row.parent_id.as_deref() == Some(parent.as_str()))
            {
                if visited >= max_rows {
                    partial = true;
                    break;
                }
                visited += 1;
                if row.entry_kind == mypikpak_domain::drive::EntryKind::Folder {
                    folder_count += 1;
                    if seen.insert(row.entry_id.clone()) {
                        stack.push(row.entry_id.clone());
                    }
                } else {
                    file_count += 1;
                    total_size_bytes = total_size_bytes.saturating_add(row.size_bytes.unwrap_or(0));
                }
            }
            if partial {
                break;
            }
        }
        Ok(Some(FolderStats {
            folder_count,
            file_count,
            total_size_bytes,
            partial,
        }))
}

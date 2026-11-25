use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::search::{
    ActiveGeneration, GenerationRecord, GenerationState, IndexPatch, IndexStatusRecord,
    IndexedEntry, IndexedRow, PatchOutcome, SearchIndexStore,
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    error::DomainError,
    error::DomainError::StorageFailed,
    search::{SearchCoverage, SearchFilter},
};

// ---------------------------------------------------------------- store

#[derive(Clone)]
pub struct StoredRow {
    pub generation: i64,
    pub row: IndexedRow,
    pub shared: bool,
    pub uploaded: bool,
}

pub type HistoryRows = Vec<(String, String, i64)>;
pub type SyncMetaMap = HashMap<String, (Option<String>, Option<i64>)>;
pub type ActivateHook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

#[derive(Default)]
pub struct MemStore {
    pub generations: Mutex<HashMap<String, Vec<GenerationRecord>>>,
    pub rows: Mutex<HashMap<String, Vec<StoredRow>>>,
    pub history: Mutex<HashMap<String, HistoryRows>>,
    pub record_calls: AtomicUsize,
    pub sync_meta: Mutex<SyncMetaMap>,
    pub fail_next_patch: std::sync::atomic::AtomicBool,
    pub between_take_and_activate: ActivateHook,
    pub after_activate: ActivateHook,
}

impl MemStore {
    pub fn active(&self, account: &str) -> Option<ActiveGeneration> {
        let generations = self.generations.lock().unwrap();
        let meta = self
            .sync_meta
            .lock()
            .unwrap()
            .get(account)
            .cloned()
            .unwrap_or((None, None));
        generations
            .get(account)?
            .iter()
            .find(|g| g.state == GenerationState::Active)
            .map(|g| ActiveGeneration {
                generation: g.generation,
                coverage: g.coverage,
                scanned_directories: g.scanned_directories,
                indexed_entries: g.indexed_entries,
                sync_time: meta.0,
                last_full_build_at_ms: meta.1,
            })
    }
}

impl SearchIndexStore for MemStore {
    fn status(&self, account: &str) -> Result<IndexStatusRecord, DomainError> {
        let generations = self.generations.lock().unwrap();
        let list = generations.get(account).cloned().unwrap_or_default();
        let meta = self
            .sync_meta
            .lock()
            .unwrap()
            .get(account)
            .cloned()
            .unwrap_or((None, None));
        Ok(IndexStatusRecord {
            active: list
                .iter()
                .find(|g| g.state == GenerationState::Active)
                .map(|g| ActiveGeneration {
                    generation: g.generation,
                    coverage: g.coverage,
                    scanned_directories: g.scanned_directories,
                    indexed_entries: g.indexed_entries,
                    sync_time: meta.0,
                    last_full_build_at_ms: meta.1,
                }),
            latest: list.iter().max_by_key(|g| g.generation).cloned(),
        })
    }

    fn begin_generation(&self, account: &str, _started_at_ms: i64) -> Result<i64, DomainError> {
        let mut generations = self.generations.lock().unwrap();
        let list = generations.entry(account.to_owned()).or_default();
        list.retain(|g| g.state != GenerationState::Failed);
        let next = list.iter().map(|g| g.generation).max().unwrap_or(0) + 1;
        list.push(GenerationRecord {
            generation: next,
            state: GenerationState::Building,
            coverage: SearchCoverage::NOT_BUILT,
            scanned_directories: 0,
            indexed_entries: 0,
            error_code: None,
        });
        Ok(next)
    }

    fn insert_batch(
        &self,
        account: &str,
        generation: i64,
        entries: &[IndexedEntry],
    ) -> Result<(), DomainError> {
        let building = self
            .generations
            .lock()
            .unwrap()
            .get(account)
            .is_some_and(|list| {
                list.iter()
                    .any(|g| g.generation == generation && g.state == GenerationState::Building)
            });
        if !building {
            return Err(StorageFailed);
        }
        let mut rows = self.rows.lock().unwrap();
        let list = rows.entry(account.to_owned()).or_default();
        let mut by_id: HashMap<String, usize> = list
            .iter()
            .enumerate()
            .filter(|(_, row)| row.generation == generation)
            .map(|(idx, row)| (row.row.entry_id.clone(), idx))
            .collect();
        for entry in entries {
            if let Some(&idx) = by_id.get(&entry.entry_id) {
                let existing = &mut list[idx];
                existing.shared = entry.shared.unwrap_or(existing.shared);
                existing.uploaded = entry.uploaded.unwrap_or(existing.uploaded);
                existing.row = IndexedRow {
                    entry_id: entry.entry_id.clone(),
                    parent_id: entry.parent_id.clone(),
                    display_name: entry.display_name.clone(),
                    folded_name: entry.folded_name.clone(),
                    entry_kind: entry.entry_kind,
                    category: entry.category,
                    size_bytes: entry.size_bytes,
                    modified_at_ms: entry.modified_at_ms,
                    starred: entry.starred,
                    location_label: String::new(),
                };
            } else {
                let idx = list.len();
                by_id.insert(entry.entry_id.clone(), idx);
                list.push(StoredRow {
                    generation,
                    shared: entry.shared.unwrap_or(false),
                    uploaded: entry.uploaded.unwrap_or(false),
                    row: IndexedRow {
                        entry_id: entry.entry_id.clone(),
                        parent_id: entry.parent_id.clone(),
                        display_name: entry.display_name.clone(),
                        folded_name: entry.folded_name.clone(),
                        entry_kind: entry.entry_kind,
                        category: entry.category,
                        size_bytes: entry.size_bytes,
                        modified_at_ms: entry.modified_at_ms,
                        starred: entry.starred,
                        location_label: String::new(),
                    },
                });
            }
        }
        Ok(())
    }

    fn activate_generation(
        &self,
        account: &str,
        generation: i64,
        coverage: SearchCoverage,
        scanned_directories: u64,
        indexed_entries: u64,
        _finished_at_ms: i64,
    ) -> Result<(), DomainError> {
        let mut generations = self.generations.lock().unwrap();
        let list = generations.entry(account.to_owned()).or_default();
        if !list
            .iter()
            .any(|g| g.generation == generation && g.state == GenerationState::Building)
        {
            return Err(StorageFailed);
        }
        list.retain(|g| g.generation == generation);
        let row = list.first_mut().expect("kept generation");
        row.state = GenerationState::Active;
        row.coverage = coverage;
        row.scanned_directories = scanned_directories;
        row.indexed_entries = indexed_entries;
        row.error_code = None;
        let mut rows = self.rows.lock().unwrap();
        let account_rows = rows.entry(account.to_owned()).or_default();
        account_rows.retain(|row| row.generation == generation);
        Ok(())
    }

    fn activate_generation_with_sync(
        &self,
        account: &str,
        generation: i64,
        coverage: SearchCoverage,
        scanned_directories: u64,
        indexed_entries: u64,
        finished_at_ms: i64,
        sync_time: Option<&str>,
        last_full_build_at_ms: i64,
        patches: &[IndexPatch],
    ) -> Result<(), DomainError> {
        if let Some(hook) = self.between_take_and_activate.lock().unwrap().take() {
            hook();
        }
        self.activate_generation(
            account,
            generation,
            coverage,
            scanned_directories,
            indexed_entries,
            finished_at_ms,
        )?;
        self.sync_meta.lock().unwrap().insert(
            account.to_owned(),
            (sync_time.map(str::to_owned), Some(last_full_build_at_ms)),
        );
        if !patches.is_empty() {
            self.apply_active_patches(account, patches, None)?;
        }
        if let Some(hook) = self.after_activate.lock().unwrap().take() {
            hook();
        }
        Ok(())
    }

    fn apply_active_patches(
        &self,
        account: &str,
        patches: &[IndexPatch],
        new_sync_time: Option<&str>,
    ) -> Result<PatchOutcome, DomainError> {
        if self
            .fail_next_patch
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            return Err(StorageFailed);
        }
        let active_gen = self
            .generations
            .lock()
            .unwrap()
            .get(account)
            .and_then(|list| list.iter().find(|g| g.state == GenerationState::Active))
            .map(|g| g.generation);
        let Some(generation) = active_gen else {
            return Ok(PatchOutcome::default());
        };
        let mut rows = self.rows.lock().unwrap();
        let list = rows.entry(account.to_owned()).or_default();
        let mut removed_rows = 0usize;
        for patch in patches {
            match patch {
                IndexPatch::Upsert(entry) => {
                    let prev = list
                        .iter()
                        .find(|row| {
                            row.generation == generation && row.row.entry_id == entry.entry_id
                        })
                        .map(|row| (row.shared, row.uploaded));
                    list.retain(|row| {
                        !(row.generation == generation && row.row.entry_id == entry.entry_id)
                    });
                    list.push(StoredRow {
                        generation,
                        shared: entry.shared.unwrap_or_else(|| prev.is_some_and(|p| p.0)),
                        uploaded: entry.uploaded.unwrap_or_else(|| prev.is_some_and(|p| p.1)),
                        row: IndexedRow {
                            entry_id: entry.entry_id.clone(),
                            parent_id: entry.parent_id.clone(),
                            display_name: entry.display_name.clone(),
                            folded_name: entry.folded_name.clone(),
                            entry_kind: entry.entry_kind,
                            category: entry.category,
                            size_bytes: entry.size_bytes,
                            modified_at_ms: entry.modified_at_ms,
                            starred: entry.starred,
                            location_label: String::new(),
                        },
                    });
                }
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
                    let before = list.len();
                    list.retain(|row| {
                        !(row.generation == generation
                            && &row.row.parent_id == parent_id
                            && !keep.contains(row.row.entry_id.as_str()))
                    });
                    removed_rows += before - list.len();
                    for entry in entries {
                        let prev = list
                            .iter()
                            .find(|row| {
                                row.generation == generation && row.row.entry_id == entry.entry_id
                            })
                            .map(|row| (row.shared, row.uploaded));
                        list.retain(|row| {
                            !(row.generation == generation && row.row.entry_id == entry.entry_id)
                        });
                        list.push(StoredRow {
                            generation,
                            shared: entry.shared.unwrap_or_else(|| prev.is_some_and(|p| p.0)),
                            uploaded: entry.uploaded.unwrap_or_else(|| prev.is_some_and(|p| p.1)),
                            row: IndexedRow {
                                entry_id: entry.entry_id.clone(),
                                parent_id: entry.parent_id.clone(),
                                display_name: entry.display_name.clone(),
                                folded_name: entry.folded_name.clone(),
                                entry_kind: entry.entry_kind,
                                category: entry.category,
                                size_bytes: entry.size_bytes,
                                modified_at_ms: entry.modified_at_ms,
                                starred: entry.starred,
                                location_label: String::new(),
                            },
                        });
                    }
                }
            }
        }
        if let Some(ts) = new_sync_time {
            let mut meta = self.sync_meta.lock().unwrap();
            let entry = meta.entry(account.to_owned()).or_insert((None, None));
            entry.0 = Some(ts.to_owned());
        }
        Ok(PatchOutcome {
            applied: true,
            removed_rows,
        })
    }

    fn fail_generation(
        &self,
        account: &str,
        generation: i64,
        error_code: &str,
        _finished_at_ms: i64,
    ) -> Result<(), DomainError> {
        let mut generations = self.generations.lock().unwrap();
        if let Some(row) = generations
            .get_mut(account)
            .and_then(|list| list.iter_mut().find(|g| g.generation == generation))
        {
            row.state = GenerationState::Failed;
            row.error_code = Some(error_code.to_owned());
        }
        let mut rows = self.rows.lock().unwrap();
        if let Some(list) = rows.get_mut(account) {
            list.retain(|row| row.generation != generation);
        }
        Ok(())
    }

    fn query_page(
        &self,
        account: &str,
        generation: i64,
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        let rows = self.rows.lock().unwrap();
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
                        current = parent.row.parent_id.clone();
                    }
                }
                segments.reverse();
                row.location_label = if segments.is_empty() {
                    "全部文件".to_owned()
                } else {
                    format!("全部文件/{}", segments.join("/"))
                };
                row
            })
            .collect())
    }

    fn history_list(&self, account: &str, limit: usize) -> Result<Vec<(String, i64)>, DomainError> {
        let history = self.history.lock().unwrap();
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

    fn history_record(
        &self,
        account: &str,
        folded_keyword: &str,
        keyword: &str,
        used_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.record_calls.fetch_add(1, Relaxed);
        let mut history = self.history.lock().unwrap();
        let list = history.entry(account.to_owned()).or_default();
        list.retain(|(folded, _, _)| folded != folded_keyword);
        list.push((folded_keyword.to_owned(), keyword.to_owned(), used_at_ms));
        Ok(())
    }

    fn history_remove(&self, account: &str, folded_keyword: &str) -> Result<(), DomainError> {
        let mut history = self.history.lock().unwrap();
        if let Some(list) = history.get_mut(account) {
            list.retain(|(folded, _, _)| folded != folded_keyword);
        }
        Ok(())
    }

    fn history_clear(&self, account: &str) -> Result<(), DomainError> {
        self.history.lock().unwrap().remove(account);
        Ok(())
    }

    fn clear_account(&self, account: &str) -> Result<(), DomainError> {
        self.generations.lock().unwrap().remove(account);
        self.rows.lock().unwrap().remove(account);
        self.sync_meta.lock().unwrap().remove(account);
        Ok(())
    }

    fn cache_bytes(&self, account: &str) -> Result<u64, DomainError> {
        let rows = self.rows.lock().unwrap();
        Ok(rows
            .get(account)
            .map(|list| {
                list.iter()
                    .map(|r| {
                        (r.row.entry_id.len()
                            + r.row.display_name.len()
                            + r.row.folded_name.len()
                            + 32) as u64
                    })
                    .sum()
            })
            .unwrap_or(0))
    }
}

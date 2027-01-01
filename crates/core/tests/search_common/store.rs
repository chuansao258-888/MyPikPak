use std::{
    collections::HashMap,
    sync::{Mutex, atomic::AtomicUsize},
};

use mypikpak_core::search::{
    ActiveGeneration, FolderCoverage, GenerationRecord, GenerationState, IndexPatch,
    IndexStatusRecord, IndexedEntry, IndexedRow, PatchOutcome, SearchIndexStore,
};
use mypikpak_domain::{
    error::DomainError,
    error::DomainError::StorageFailed,
    search::{SearchCoverage, SearchFilter},
};

use super::{store_patch, store_query, store_stats};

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

/// Test gate: `apply_active_patches` signals `entered` and then blocks until
/// `release` fires (bounded by a timeout) before applying.
pub struct ApplyGate {
    pub entered: std::sync::mpsc::Sender<()>,
    pub release: std::sync::mpsc::Receiver<()>,
}

#[derive(Default)]
pub struct MemStore {
    pub generations: Mutex<HashMap<String, Vec<GenerationRecord>>>,
    pub rows: Mutex<HashMap<String, Vec<StoredRow>>>,
    pub history: Mutex<HashMap<String, HistoryRows>>,
    pub record_calls: AtomicUsize,
    pub entry_calls: AtomicUsize,
    /// S9: number of `apply_active_patches` calls (proves per-page / per-chunk
    /// applies) and the `new_sync_time` each was given (proves watermark
    /// advancement order).
    pub apply_calls: AtomicUsize,
    pub apply_sync_times: Mutex<Vec<Option<String>>>,
    pub entries_by_ids_calls: AtomicUsize,
    pub entries_by_ids_batch_sizes: Mutex<Vec<usize>>,
    pub sync_meta: Mutex<SyncMetaMap>,
    pub fail_next_patch: std::sync::atomic::AtomicBool,
    /// S19/BRW-B19d (test 5): makes every `children` read fail while set, so a
    /// test can prove a reconcile commit treats a failed stored read as
    /// structural.
    pub fail_children: std::sync::atomic::AtomicBool,
    /// FB-20 purge-retry test: total calls, successes, and the first call index
    /// that still fails.
    pub purge_calls: std::sync::atomic::AtomicUsize,
    pub purge_successes: std::sync::atomic::AtomicUsize,
    pub fail_purge_until: std::sync::atomic::AtomicUsize,
    pub between_take_and_activate: ActivateHook,
    pub after_activate: ActivateHook,
    pub apply_gate: Mutex<Option<ApplyGate>>,
    pub folder_coverage: Mutex<HashMap<(String, String), FolderCoverage>>,
    pub predates_0008: Mutex<HashMap<String, bool>>,
    /// Persisted facet first pages, keyed by (account, facet). Only page 1
    /// (no cursor) is stored, matching `remember_facet_page`.
    pub facet_snapshots: Mutex<
        std::collections::BTreeMap<(String, String), Vec<mypikpak_domain::drive::DriveEntry>>,
    >,
}

impl MemStore {
    pub fn arm_apply_gate(&self) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        *self.apply_gate.lock().unwrap() = Some(ApplyGate {
            entered: entered_tx,
            release: release_rx,
        });
        (entered_rx, release_tx)
    }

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
    fn entries_named(
        &self,
        account: &str,
        parent_id: Option<&str>,
        name: &str,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        Ok(self
            .children(account, parent_id)?
            .into_iter()
            .filter(|row| row.display_name == name)
            .take(11)
            .collect())
    }

    fn children(
        &self,
        account: &str,
        parent_id: Option<&str>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        if self
            .fail_children
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Err(StorageFailed);
        }
        let generation = self
            .active(account)
            .map(|active| active.generation)
            .or_else(|| {
                self.generations
                    .lock()
                    .unwrap()
                    .get(account)?
                    .iter()
                    .filter(|g| g.state == GenerationState::Building)
                    .max_by_key(|g| g.generation)
                    .map(|g| g.generation)
            });
        Ok(self
            .rows
            .lock()
            .unwrap()
            .get(account)
            .into_iter()
            .flatten()
            .filter(|stored| {
                Some(stored.generation) == generation
                    && stored.row.parent_id.as_deref() == parent_id
            })
            .map(|stored| stored.row.clone())
            .collect())
    }

    fn entry(&self, account: &str, entry_id: &str) -> Result<Option<IndexedRow>, DomainError> {
        self.entry_calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let generation = self.active(account).map(|active| active.generation);
        Ok(self
            .rows
            .lock()
            .unwrap()
            .get(account)
            .into_iter()
            .flatten()
            .find(|stored| Some(stored.generation) == generation && stored.row.entry_id == entry_id)
            .map(|stored| stored.row.clone()))
    }

    fn entries_by_ids(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.entries_by_ids_calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.entries_by_ids_batch_sizes
            .lock()
            .unwrap()
            .push(entry_ids.len());
        let generation = self.active(account).map(|active| active.generation);
        let rows = self.rows.lock().unwrap();
        let stored = rows.get(account);
        Ok(entry_ids
            .iter()
            .filter_map(|entry_id| {
                stored.into_iter().flatten().find_map(|row| {
                    (Some(row.generation) == generation && row.row.entry_id == *entry_id)
                        .then(|| row.row.clone())
                })
            })
            .collect())
    }

    fn folder_stats(
        &self,
        account: &str,
        folder_id: &str,
        max_rows: u64,
        _timeout_ms: u64,
    ) -> Result<Option<mypikpak_domain::drive::FolderStats>, DomainError> {
        store_stats::folder_stats(self, account, folder_id, max_rows)
    }

    fn facet_entries(
        &self,
        account: &str,
        facet: mypikpak_domain::drive::DriveFacet,
        created_after_ms: Option<i64>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        let generation = self.active(account).map(|active| active.generation);
        Ok(self
            .rows
            .lock()
            .unwrap()
            .get(account)
            .into_iter()
            .flatten()
            .filter(|stored| Some(stored.generation) == generation)
            .filter(|stored| match facet {
                mypikpak_domain::drive::DriveFacet::Starred => stored.row.starred,
                mypikpak_domain::drive::DriveFacet::Recent => {
                    stored.row.created_at_ms.unwrap_or(i64::MIN)
                        >= created_after_ms.unwrap_or(i64::MIN)
                }
            })
            .map(|stored| stored.row.clone())
            .collect())
    }

    fn recent_created_at_complete(&self, account: &str) -> Result<bool, DomainError> {
        let Some(active) = self.active(account) else {
            return Ok(false);
        };
        if active.coverage.completeness != mypikpak_domain::search::CoverageCompleteness::Complete {
            return Ok(false);
        }
        Ok(self
            .rows
            .lock()
            .unwrap()
            .get(account)
            .into_iter()
            .flatten()
            .filter(|row| row.generation == active.generation)
            .all(|row| row.row.created_at_ms.is_some()))
    }

    fn active_generation_predates_0008(&self, account: &str) -> Result<bool, DomainError> {
        Ok(self
            .predates_0008
            .lock()
            .unwrap()
            .get(account)
            .copied()
            .unwrap_or(false))
    }

    fn preview_children(
        &self,
        account: &str,
        parent_ids: &[String],
        limit: usize,
    ) -> Result<Vec<(String, IndexedRow)>, DomainError> {
        let generation = self.active(account).map(|active| active.generation);
        let rows = self.rows.lock().unwrap();
        let mut counts = HashMap::<String, usize>::new();
        let mut out = Vec::new();
        for stored in rows.get(account).into_iter().flatten().filter(|stored| {
            Some(stored.generation) == generation
                && stored
                    .row
                    .parent_id
                    .as_ref()
                    .is_some_and(|parent| parent_ids.contains(parent))
                && stored.row.entry_kind == mypikpak_domain::drive::EntryKind::File
                && matches!(
                    stored.row.category,
                    mypikpak_domain::drive::EntryCategory::Image
                        | mypikpak_domain::drive::EntryCategory::Video
                )
        }) {
            let parent = stored.row.parent_id.clone().expect("filtered parent");
            let count = counts.entry(parent.clone()).or_default();
            if *count < limit {
                out.push((parent, stored.row.clone()));
                *count += 1;
            }
        }
        Ok(out)
    }

    fn folder_coverage(
        &self,
        account: &str,
        parent_id: Option<&str>,
    ) -> Result<FolderCoverage, DomainError> {
        if let Some(value) = self
            .folder_coverage
            .lock()
            .unwrap()
            .get(&(account.into(), parent_id.unwrap_or("").into()))
            .copied()
        {
            return Ok(value);
        }
        Ok(FolderCoverage {
            complete: self.active(account).is_some_and(|active| {
                active.coverage.completeness
                    == mypikpak_domain::search::CoverageCompleteness::Complete
            }),
            last_reconciled_at_ms: None,
        })
    }

    fn mark_folder_coverage(
        &self,
        account: &str,
        parent_id: Option<&str>,
        complete: bool,
        last_reconciled_at_ms: Option<i64>,
    ) -> Result<(), DomainError> {
        self.folder_coverage.lock().unwrap().insert(
            (account.into(), parent_id.unwrap_or("").into()),
            FolderCoverage {
                complete,
                last_reconciled_at_ms,
            },
        );
        Ok(())
    }

    fn mark_generation_folder_coverage(
        &self,
        account: &str,
        generation: i64,
        parent_id: Option<&str>,
        complete: bool,
        last_reconciled_at_ms: Option<i64>,
    ) -> Result<(), DomainError> {
        let building = self
            .generations
            .lock()
            .unwrap()
            .get(account)
            .is_some_and(|rows| {
                rows.iter().any(|row| {
                    row.generation == generation && row.state == GenerationState::Building
                })
            });
        if !building {
            return Err(StorageFailed);
        }
        self.folder_coverage.lock().unwrap().insert(
            (account.into(), parent_id.unwrap_or("").into()),
            FolderCoverage {
                complete,
                last_reconciled_at_ms,
            },
        );
        Ok(())
    }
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
            sync_time: None,
            resume_page_token: None,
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
                };
            } else {
                let idx = list.len();
                by_id.insert(entry.entry_id.clone(), idx);
                list.push(StoredRow {
                    generation,
                    shared: entry.shared.unwrap_or(false),
                    uploaded: entry.uploaded.unwrap_or(false),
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
        }
        Ok(())
    }

    fn commit_build_page(
        &self,
        account: &str,
        generation: i64,
        entries: &[IndexedEntry],
        resume_page_token: Option<&str>,
        sync_time: Option<&str>,
        scanned_directories: u64,
        indexed_entries: u64,
    ) -> Result<(), DomainError> {
        self.insert_batch(account, generation, entries)?;
        let mut generations = self.generations.lock().unwrap();
        let list = generations.get_mut(account).ok_or(StorageFailed)?;
        let gen_row = list
            .iter_mut()
            .find(|g| g.generation == generation && g.state == GenerationState::Building)
            .ok_or(StorageFailed)?;
        gen_row.resume_page_token = resume_page_token.map(str::to_owned);
        if gen_row.sync_time.is_none() {
            gen_row.sync_time = sync_time.map(str::to_owned);
        }
        gen_row.scanned_directories = scanned_directories;
        gen_row.indexed_entries = indexed_entries;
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
        store_patch::apply_active_patches(self, account, patches, new_sync_time)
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
        store_query::query_page(
            self,
            account,
            generation,
            folded_keyword,
            filter,
            after,
            limit,
        )
    }

    fn query_generations_sorted(
        &self,
        account: &str,
        generations: &[i64],
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        sort: mypikpak_domain::search::SearchSortSpec,
        after: Option<&mypikpak_domain::search::SearchSortKey>,
        limit: u64,
    ) -> Result<(Vec<IndexedRow>, bool), DomainError> {
        store_query::query_generations_sorted(
            self,
            account,
            generations,
            folded_keyword,
            filter,
            sort,
            after,
            limit,
        )
    }

    fn query_generations(
        &self,
        account: &str,
        generations: &[i64],
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        store_query::query_generations(
            self,
            account,
            generations,
            folded_keyword,
            filter,
            after,
            limit,
        )
    }

    fn history_list(&self, account: &str, limit: usize) -> Result<Vec<(String, i64)>, DomainError> {
        store_query::history_list(self, account, limit)
    }

    fn history_record(
        &self,
        account: &str,
        folded_keyword: &str,
        keyword: &str,
        used_at_ms: i64,
    ) -> Result<(), DomainError> {
        store_query::history_record(self, account, folded_keyword, keyword, used_at_ms)
    }

    fn history_remove(&self, account: &str, folded_keyword: &str) -> Result<(), DomainError> {
        store_query::history_remove(self, account, folded_keyword)
    }

    fn history_clear(&self, account: &str) -> Result<(), DomainError> {
        store_query::history_clear(self, account)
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

    fn save_facet_page_snapshot(
        &self,
        account: &str,
        query: &mypikpak_domain::drive::DriveFacetQuery,
        entries: &[mypikpak_domain::drive::DriveEntry],
    ) -> Result<(), DomainError> {
        // Mirrors `remember_facet_page`: only the first page is persisted.
        if query.cursor.is_some() {
            return Ok(());
        }
        self.facet_snapshots.lock().unwrap().insert(
            (account.to_owned(), format!("{:?}", query.facet)),
            entries.to_vec(),
        );
        Ok(())
    }

    fn load_facet_page_snapshot(
        &self,
        account: &str,
        query: &mypikpak_domain::drive::DriveFacetQuery,
    ) -> Result<Option<Vec<mypikpak_domain::drive::DriveEntry>>, DomainError> {
        Ok(self
            .facet_snapshots
            .lock()
            .unwrap()
            .get(&(account.to_owned(), format!("{:?}", query.facet)))
            .cloned())
    }

    fn purge_internal_staging(
        &self,
        _account: &str,
        _generation: i64,
    ) -> Result<usize, DomainError> {
        use std::sync::atomic::Ordering::SeqCst;
        let call = self.purge_calls.fetch_add(1, SeqCst) + 1;
        if call <= self.fail_purge_until.load(SeqCst) {
            return Err(StorageFailed);
        }
        self.purge_successes.fetch_add(1, SeqCst);
        Ok(0)
    }
}

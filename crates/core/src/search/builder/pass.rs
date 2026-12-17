use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
    sync::atomic::Ordering::Relaxed,
};

use mypikpak_domain::{
    drive::{EntryId, EntryKind},
    error::DomainError,
    search::{CoverageCompleteness, CoverageReason, CoverageSource, SearchCoverage},
    time::parse_rfc3339_utc_ms,
};

use crate::search::{
    INDEX_DIRECTORY_LIMIT, LIST_ALL_PAGE_SIZE, SearchService,
    builder::{BuildRun, store_call},
    fold::fold_name,
    ports::IndexedEntry,
    query::error_code,
    track_max_sync_time,
};

const INSERT_BATCH: usize = LIST_ALL_PAGE_SIZE;

fn hash_parent(parent: Option<&str>) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    if let Some(id) = parent {
        for byte in id.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

enum ListAllOutcome {
    Unsupported,
    Failed(&'static str),
}

impl SearchService {
    pub(super) async fn build_pass(
        &self,
        build: &BuildRun,
    ) -> Result<(u64, u64, SearchCoverage, Option<String>), &'static str> {
        match self.build_list_all_pass(build).await {
            Ok(result) => Ok(result),
            Err(ListAllOutcome::Unsupported) => {
                let (scanned, indexed, coverage) = self.build_crawl_pass(build).await?;
                Ok((scanned, indexed, coverage, None))
            }
            Err(ListAllOutcome::Failed(reason)) => Err(reason),
        }
    }

    async fn build_list_all_pass(
        &self,
        build: &BuildRun,
    ) -> Result<(u64, u64, SearchCoverage, Option<String>), ListAllOutcome> {
        let mut seen: HashSet<Option<String>> = HashSet::new();
        let mut seen_parent_hashes: HashSet<u64> = HashSet::new();
        let mut page_token: Option<String> = build.resume_page_token.clone();
        // D9c (S9): watermark = MAX over pages by parsed instant (a resume seeds
        // from the persisted initial value). commit_build_page keeps its COALESCE
        // first-wins write; the tracked max is what activates (PR-5).
        let mut max_sync_time: Option<(i64, String)> = None;
        track_max_sync_time(&mut max_sync_time, build.initial_sync_time.as_deref());
        let mut indexed: u64 = build.initial_indexed;
        let mut partial = false;
        let mut batch: Vec<IndexedEntry> = Vec::with_capacity(INSERT_BATCH);
        let entry_limit = self.entry_limit();

        loop {
            if build.cancel.load(Relaxed) {
                return Err(ListAllOutcome::Failed("cancelled"));
            }
            self.session
                .with_committed_account(&build.session_id, Some(build.epoch), |_, live| {
                    (live == &build.account)
                        .then_some(())
                        .ok_or(DomainError::SessionChanged)
                })
                .map_err(|_| ListAllOutcome::Failed("session_changed"))?;

            if !seen.insert(page_token.clone()) {
                return Err(ListAllOutcome::Failed("duplicate_cursor"));
            }

            let page = match build
                .source
                .list_all(&build.account, page_token.as_deref())
                .await
            {
                Ok(page) => page,
                Err(DomainError::UnsupportedCapability) if page_token.is_none() => {
                    return Err(ListAllOutcome::Unsupported);
                }
                Err(error) => return Err(ListAllOutcome::Failed(error_code(&error))),
            };

            track_max_sync_time(&mut max_sync_time, page.sync_time.as_deref());
            if page.skipped_entries > 0 {
                *crate::shared::sync::lock(&self.state)
                    .skipped_entries
                    .entry(build.account.clone())
                    .or_insert(0) += page.skipped_entries;
            }

            for item in &page.items {
                if item.trashed {
                    continue;
                }
                let parent_id = item.parent_id.as_ref().map(|id| id.0.clone());
                seen_parent_hashes.insert(hash_parent(parent_id.as_deref()));
                let entry = &item.entry;
                batch.push(IndexedEntry {
                    width: entry.width,
                    height: entry.height,
                    entry_id: entry.id.0.clone(),
                    parent_id,
                    display_name: entry.name.clone(),
                    folded_name: fold_name(&entry.name),
                    entry_kind: entry.kind,
                    category: entry.category,
                    size_bytes: entry.size_bytes,
                    content_hash: entry.content_hash.clone(),
                    modified_at_ms: parse_rfc3339_utc_ms(entry.modified_at.as_deref()),
                    created_at_ms: parse_rfc3339_utc_ms(item.created_at.as_deref()),
                    starred: entry.starred,
                    shared: Some(item.shared),
                    uploaded: Some(item.uploaded),
                });
            }

            if self.is_fenced(build) {
                return Err(ListAllOutcome::Failed("cancelled"));
            }
            indexed += batch.len() as u64;
            let hit_limit = indexed >= entry_limit;
            let resume_token = if hit_limit {
                None
            } else {
                page.next_token.as_deref()
            };
            let scanned_now = (seen_parent_hashes.len() as u64)
                .max(build.initial_scanned)
                .max(1);
            let store = Arc::clone(&build.store);
            let account = build.account.clone();
            let generation = build.generation;
            let batch_to_commit = std::mem::take(&mut batch);
            let resume_token = resume_token.map(str::to_owned);
            let sync_time = max_sync_time.as_ref().map(|(_, s)| s.clone());
            store_call(move || {
                store.commit_build_page(
                    &account,
                    generation,
                    &batch_to_commit,
                    resume_token.as_deref(),
                    sync_time.as_deref(),
                    scanned_now,
                    indexed,
                )
            })
            .await
            .map_err(|error| ListAllOutcome::Failed(error_code(&error)))?;
            self.invalidate_cache_bytes(&build.account);
            batch = Vec::with_capacity(INSERT_BATCH);

            if hit_limit {
                partial = true;
                break;
            }

            let Some(next) = page.next_token else {
                break;
            };
            if seen.contains(&Some(next.clone())) {
                return Err(ListAllOutcome::Failed("duplicate_cursor"));
            }
            self.foreground_gate
                .yield_if_busy(std::time::Duration::from_millis(
                    crate::limits::FOREGROUND_YIELD_MS,
                ))
                .await;
            page_token = Some(next);
        }

        let scanned = (seen_parent_hashes.len() as u64)
            .max(build.initial_scanned)
            .max(1);
        let coverage = SearchCoverage {
            source: CoverageSource::Local,
            completeness: if partial {
                CoverageCompleteness::Partial
            } else {
                CoverageCompleteness::Complete
            },
            reason: partial.then_some(CoverageReason::Limit),
        };
        Ok((scanned, indexed, coverage, max_sync_time.map(|(_, s)| s)))
    }

    async fn build_crawl_pass(
        &self,
        build: &BuildRun,
    ) -> Result<(u64, u64, SearchCoverage), &'static str> {
        let mut queue: VecDeque<Option<EntryId>> = VecDeque::from([None]);
        let mut scanned: u64 = 0;
        let mut indexed: u64 = 0;
        let mut partial = false;
        let mut batch: Vec<IndexedEntry> = Vec::new();
        'walk: while let Some(parent) = queue.pop_front() {
            let mut seen: HashSet<Option<String>> = HashSet::new();
            let mut cursor: Option<String> = None;
            loop {
                self.foreground_gate
                    .yield_if_busy(std::time::Duration::from_millis(
                        crate::limits::FOREGROUND_YIELD_MS,
                    ))
                    .await;
                if build.cancel.load(Relaxed) {
                    return Err("cancelled");
                }
                self.session
                    .with_committed_account(&build.session_id, Some(build.epoch), |_, live| {
                        (live == &build.account)
                            .then_some(())
                            .ok_or(DomainError::SessionChanged)
                    })
                    .map_err(|_| "session_changed")?;
                let page = build
                    .source
                    .list_children(&build.account, parent.as_ref(), cursor.as_deref())
                    .await
                    .map_err(|error| error_code(&error))?;
                if !seen.insert(cursor.clone()) {
                    // A re-used cursor means upstream is looping; never
                    // activate a corrupt generation (M7-D01).
                    return Err("duplicate_cursor");
                }
                for child in &page.items {
                    let entry = &child.entry;
                    if entry.kind == EntryKind::Folder && Some(&entry.id) != parent.as_ref() {
                        queue.push_back(Some(entry.id.clone()));
                    }
                    batch.push(IndexedEntry {
                        width: entry.width,
                        height: entry.height,
                        entry_id: entry.id.0.clone(),
                        parent_id: parent.as_ref().map(|id| id.0.clone()),
                        display_name: entry.name.clone(),
                        folded_name: fold_name(&entry.name),
                        entry_kind: entry.kind,
                        category: entry.category,
                        size_bytes: entry.size_bytes,
                        content_hash: entry.content_hash.clone(),
                        modified_at_ms: parse_rfc3339_utc_ms(entry.modified_at.as_deref()),
                        created_at_ms: parse_rfc3339_utc_ms(child.created_at.as_deref()),
                        starred: entry.starred,
                        shared: Some(child.shared),
                        uploaded: Some(child.uploaded),
                    });
                }
                if batch.len() >= INSERT_BATCH {
                    let store = Arc::clone(&build.store);
                    let account = build.account.clone();
                    let generation = build.generation;
                    let batch_to_insert = std::mem::take(&mut batch);
                    let batch_len = batch_to_insert.len() as u64;
                    store_call(move || store.insert_batch(&account, generation, &batch_to_insert))
                        .await
                        .map_err(|error| error_code(&error))?;
                    self.invalidate_cache_bytes(&build.account);
                    indexed += batch_len;
                    batch = Vec::new();
                }
                if indexed + batch.len() as u64 >= self.entry_limit() {
                    partial = true;
                    break 'walk;
                }
                let Some(next) = page.next_cursor else {
                    break;
                };
                cursor = Some(next);
            }
            let store = Arc::clone(&build.store);
            let account = build.account.clone();
            let generation = build.generation;
            let parent_id = parent.as_ref().map(|id| id.0.clone());
            let reconciled_at = self.clock.now_ms();
            store_call(move || {
                store.mark_generation_folder_coverage(
                    &account,
                    generation,
                    parent_id.as_deref(),
                    true,
                    Some(reconciled_at),
                )
            })
            .await
            .map_err(|error| error_code(&error))?;
            scanned += 1;
            if scanned >= INDEX_DIRECTORY_LIMIT {
                partial = true;
                break 'walk;
            }
        }
        if !batch.is_empty() {
            if self.is_fenced(build) {
                return Err("cancelled");
            }
            let store = Arc::clone(&build.store);
            let account = build.account.clone();
            let generation = build.generation;
            let batch_to_insert = std::mem::take(&mut batch);
            let batch_len = batch_to_insert.len() as u64;
            store_call(move || store.insert_batch(&account, generation, &batch_to_insert))
                .await
                .map_err(|error| error_code(&error))?;
            self.invalidate_cache_bytes(&build.account);
            indexed += batch_len;
        }
        let coverage = SearchCoverage {
            source: CoverageSource::Local,
            completeness: if partial {
                CoverageCompleteness::Partial
            } else {
                CoverageCompleteness::Complete
            },
            reason: partial.then_some(CoverageReason::Limit),
        };
        Ok((scanned, indexed, coverage))
    }
}

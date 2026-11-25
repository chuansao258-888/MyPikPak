use std::{
    collections::{HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

use mypikpak_domain::{
    drive::{EntryId, EntryKind},
    error::DomainError,
    search::{
        CoverageCompleteness, CoverageReason, CoverageSource, SearchCoverage, SearchIndexState,
    },
    session::AccountScope,
    time::parse_rfc3339_utc_ms,
};

use super::{
    INDEX_DIRECTORY_LIMIT, INDEX_ENTRY_LIMIT, LIST_ALL_PAGE_SIZE, SearchService,
    fold::fold_name,
    ports::{IndexPatch, IndexedEntry, SearchIndexSource, SearchIndexStore},
    query::error_code,
};

const INSERT_BATCH: usize = LIST_ALL_PAGE_SIZE;

pub(super) struct Building {
    pub(super) account: AccountScope,
    pub(super) generation: i64,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) patch_log: Arc<Mutex<Vec<IndexPatch>>>,
}

struct BuildRun {
    source: Arc<dyn SearchIndexSource>,
    store: Arc<dyn SearchIndexStore>,
    session_id: String,
    account: AccountScope,
    epoch: u64,
    clear_epoch: u64,
    generation: i64,
    cancel: Arc<AtomicBool>,
    patch_log: Arc<Mutex<Vec<IndexPatch>>>,
}

impl SearchService {
    pub fn rebuild(
        self: &Arc<Self>,
        expected_session_id: &str,
    ) -> Result<SearchIndexState, DomainError> {
        self.capability
            .require_enabled(crate::drive::LIST_OPERATION)?;
        if self.source.is_none() || self.store.is_none() {
            return Err(DomainError::UnsupportedCapability);
        }
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        self.state
            .lock()
            .unwrap()
            .suppressed_auto_builds
            .remove(&account);
        self.start_build(expected_session_id)?;
        self.status_snapshot(expected_session_id)
    }

    pub fn cancel_rebuild(
        &self,
        expected_session_id: &str,
    ) -> Result<SearchIndexState, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        // Idempotent: cancel only fences the in-flight generation; the
        // previous active generation keeps serving (M7-D01).
        let pending = self
            .state
            .lock()
            .unwrap()
            .building
            .as_ref()
            .filter(|build| build.account == account)
            .map(|build| (build.generation, build.cancel.clone()));
        if let Some((generation, flag)) = pending {
            flag.store(true, Relaxed);
            // Fail the new generation now; the builder's late batches and
            // activation attempt are fenced by the same flag.
            let _ =
                self.store_ref()?
                    .fail_generation(&account, generation, "cancelled", self.now_ms());
        }
        self.status_snapshot(expected_session_id)
    }

    pub(super) fn start_build(
        self: &Arc<Self>,
        expected_session_id: &str,
    ) -> Result<(), DomainError> {
        let source = self
            .source
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?
            .clone();
        let store = Arc::clone(self.store_ref()?);
        let (session_id, account, epoch) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    Ok((expected_session_id.to_owned(), account.clone(), epoch))
                })?;
        let mut state = self.state.lock().unwrap();
        if state.building.is_some() {
            // Single flight: an ongoing build (any account) keeps its status.
            return Ok(());
        }
        let clear_epoch = state.clear_epochs.get(&account).copied().unwrap_or(0);
        let generation = store.begin_generation(&account, self.now_ms())?;
        let cancel = Arc::new(AtomicBool::new(false));
        let patch_log = Arc::new(Mutex::new(Vec::new()));
        state.building = Some(Building {
            account: account.clone(),
            generation,
            cancel: cancel.clone(),
            patch_log: patch_log.clone(),
        });
        drop(state);
        let build = BuildRun {
            source,
            store: store.clone(),
            session_id,
            account: account.clone(),
            epoch,
            clear_epoch,
            generation,
            cancel,
            patch_log: patch_log.clone(),
        };
        let service = Arc::clone(self);
        tokio::spawn(async move {
            let activated = service.run_build(build).await;
            let mut state = service.state.lock().unwrap();
            if activated {
                // Replay late patches and clear `building` inside one state-lock
                // section so an older logged patch can never overwrite a newer
                // direct one (M7A-IR-18).
                let late_patches = std::mem::take(&mut *patch_log.lock().unwrap());
                if !late_patches.is_empty() {
                    let _ = store.apply_active_patches(&account, &late_patches, None);
                }
            } else {
                // Failed/cancelled build: discard the log because those patches
                // were already applied to the active generation.
                patch_log.lock().unwrap().clear();
            }
            if state
                .building
                .as_ref()
                .is_some_and(|build| build.generation == generation)
            {
                state.building = None;
            }
        });
        Ok(())
    }

    fn is_fenced(&self, build: &BuildRun) -> bool {
        build.cancel.load(Relaxed)
            || self
                .state
                .lock()
                .unwrap()
                .clear_epochs
                .get(&build.account)
                .copied()
                .unwrap_or(0)
                != build.clear_epoch
    }

    async fn run_build(&self, build: BuildRun) -> bool {
        let outcome = self.build_pass(&build).await;
        let now = self.now_ms();
        match outcome {
            Ok((scanned, indexed, coverage, sync_time)) => {
                // Activation runs once more behind the session fence so a
                // stale generation can never become visible (LOGIC-03).
                let fenced = self
                    .session
                    .with_committed_account(&build.session_id, Some(build.epoch), |_, live| {
                        (live == &build.account)
                            .then_some(())
                            .ok_or(DomainError::SessionChanged)
                    })
                    .is_ok();
                if !fenced || self.is_fenced(&build) {
                    let _ = build.store.fail_generation(
                        &build.account,
                        build.generation,
                        "cancelled",
                        now,
                    );
                    false
                } else {
                    let patches = std::mem::take(&mut *build.patch_log.lock().unwrap());
                    if let Err(error) = build.store.activate_generation_with_sync(
                        &build.account,
                        build.generation,
                        coverage,
                        scanned,
                        indexed,
                        now,
                        sync_time.as_deref(),
                        now,
                        &patches,
                    ) {
                        let _ = build.store.fail_generation(
                            &build.account,
                            build.generation,
                            error_code(&error),
                            now,
                        );
                        false
                    } else {
                        true
                    }
                }
            }
            Err(reason) => {
                // An explicit cancel already failed the generation with its
                // own code; never overwrite it with a late error.
                if !build.cancel.load(Relaxed) {
                    let _ =
                        build
                            .store
                            .fail_generation(&build.account, build.generation, reason, now);
                }
                false
            }
        }
    }

    async fn build_pass(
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
        let mut seen_parents: HashSet<Option<String>> = HashSet::new();
        let mut page_token: Option<String> = None;
        let mut first_sync_time: Option<String> = None;
        let mut indexed: u64 = 0;
        let mut partial = false;
        let mut batch: Vec<IndexedEntry> = Vec::new();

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

            if page_token.is_none() {
                first_sync_time = page.sync_time;
            }

            for item in &page.items {
                if item.trashed {
                    continue;
                }
                let parent_id = item.parent_id.as_ref().map(|id| id.0.clone());
                seen_parents.insert(parent_id.clone());
                let entry = &item.entry;
                batch.push(IndexedEntry {
                    entry_id: entry.id.0.clone(),
                    parent_id,
                    display_name: entry.name.clone(),
                    folded_name: fold_name(&entry.name),
                    entry_kind: entry.kind,
                    category: entry.category,
                    size_bytes: entry.size_bytes,
                    modified_at_ms: parse_rfc3339_utc_ms(entry.modified_at.as_deref()),
                    starred: entry.starred,
                    shared: Some(item.shared),
                    uploaded: Some(item.uploaded),
                });
            }

            if batch.len() >= INSERT_BATCH {
                build
                    .store
                    .insert_batch(&build.account, build.generation, &batch)
                    .map_err(|error| ListAllOutcome::Failed(error_code(&error)))?;
                indexed += batch.len() as u64;
                batch.clear();
            }

            if indexed + batch.len() as u64 >= INDEX_ENTRY_LIMIT {
                partial = true;
                break;
            }

            let Some(next) = page.next_token else {
                break;
            };
            if seen.contains(&Some(next.clone())) {
                return Err(ListAllOutcome::Failed("duplicate_cursor"));
            }
            page_token = Some(next);
        }

        if !batch.is_empty() {
            if self.is_fenced(build) {
                return Err(ListAllOutcome::Failed("cancelled"));
            }
            build
                .store
                .insert_batch(&build.account, build.generation, &batch)
                .map_err(|error| ListAllOutcome::Failed(error_code(&error)))?;
            indexed += batch.len() as u64;
        }

        let scanned = (seen_parents.len() as u64).max(1);
        let coverage = SearchCoverage {
            source: CoverageSource::Local,
            completeness: if partial {
                CoverageCompleteness::Partial
            } else {
                CoverageCompleteness::Complete
            },
            reason: partial.then_some(CoverageReason::Limit),
        };
        Ok((scanned, indexed, coverage, first_sync_time))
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
                        entry_id: entry.id.0.clone(),
                        parent_id: parent.as_ref().map(|id| id.0.clone()),
                        display_name: entry.name.clone(),
                        folded_name: fold_name(&entry.name),
                        entry_kind: entry.kind,
                        category: entry.category,
                        size_bytes: entry.size_bytes,
                        modified_at_ms: parse_rfc3339_utc_ms(entry.modified_at.as_deref()),
                        starred: entry.starred,
                        shared: Some(child.shared),
                        uploaded: Some(child.uploaded),
                    });
                }
                if batch.len() >= INSERT_BATCH {
                    build
                        .store
                        .insert_batch(&build.account, build.generation, &batch)
                        .map_err(|error| error_code(&error))?;
                    indexed += batch.len() as u64;
                    batch.clear();
                }
                if indexed + batch.len() as u64 >= INDEX_ENTRY_LIMIT {
                    partial = true;
                    break 'walk;
                }
                let Some(next) = page.next_cursor else {
                    break;
                };
                cursor = Some(next);
            }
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
            build
                .store
                .insert_batch(&build.account, build.generation, &batch)
                .map_err(|error| error_code(&error))?;
            indexed += batch.len() as u64;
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

enum ListAllOutcome {
    Unsupported,
    Failed(&'static str),
}

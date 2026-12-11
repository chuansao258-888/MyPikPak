use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex as StdMutex},
};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, DriveEntryDetail, DriveFacet, DriveFacetQuery, DriveListQuery,
        DrivePage, EntryId, FilterCategory, FolderCreateOutcome, MutationOutcome, RenameOutcome,
    },
    error::DomainError,
    session::AccountScope,
    time::parse_rfc3339_utc_ms,
    trash::{EmptyOutcome, RestoreOutcome, TrashListQuery, TrashPage},
};

use crate::{
    drive::{DriveFuture, DriveRemote},
    search::{
        SearchService,
        fold::fold_name,
        ports::{IndexPatch, IndexedEntry},
    },
    trash::{TrashFuture, TrashRemote},
};
use tokio::sync::Mutex;

use super::{
    browse_diff::BrowseTracker, folder_reconcile, reconcile_scope::ScopeEpochs, upload_refresh,
};

const RECONCILE_COOLDOWN_MS: i64 = 30_000;
/// THC-S16e (user 2026-12-11 「缩到 0.25 秒」, was 1 000 ms): a folder with
/// local rows waits this long before its reconcile, so a fast click-through
/// still skips passing folders while the first page's signed links arrive
/// early enough for the first screen's direct upgrade.
pub const FOLDER_RECONCILE_SETTLE_MS: u32 = 250;

fn to_indexed(entry: &DriveEntry, parent_id: Option<&EntryId>) -> IndexedEntry {
    IndexedEntry {
        width: entry.width,
        height: entry.height,
        entry_id: entry.id.0.clone(),
        parent_id: parent_id.map(|id| id.0.clone()),
        display_name: entry.name.clone(),
        folded_name: fold_name(&entry.name),
        entry_kind: entry.kind,
        category: entry.category,
        size_bytes: entry.size_bytes,
        content_hash: entry.content_hash.clone(),
        modified_at_ms: parse_rfc3339_utc_ms(entry.modified_at.as_deref()),
        created_at_ms: parse_rfc3339_utc_ms(entry.created_at.as_deref()),
        starred: entry.starred,
        shared: None,
        uploaded: None,
    }
}

/// Port decorator around `DriveRemote` for L1 write-through, L2 browse-diff,
/// L3 triggers, and L4 missing-entry self-repair (M7-R3).
/// Search failures are swallowed so they never alter the wrapped drive result.
pub struct ObservedDriveRemote {
    // UPL-PR-2: `upload_refresh.rs` (same `incremental` module) reuses these
    // parts to run the TRF-U06 completion refresh; kept at `pub(super)`.
    pub(super) inner: Arc<dyn DriveRemote>,
    pub(super) search: Arc<SearchService>,
    tracker: StdMutex<BrowseTracker>,
    pub(super) scope_epochs: Arc<Mutex<ScopeEpochs>>,
    pub(super) upload_refresh: Arc<StdMutex<upload_refresh::UploadRefreshRegistry>>,
    starred_reconcile: Arc<StdMutex<HashSet<String>>>,
    /// BRW-B20b: ids listed by the latest Recent server-fallback chain per
    /// account, so continuation pages can drop descendants of added roots.
    recent_server_chains: StdMutex<HashMap<String, HashSet<String>>>,
}

/// Upper bound per Recent chain; beyond it the root filter stops recording.
const RECENT_SERVER_CHAIN_MAX: usize = 20_000;

impl ObservedDriveRemote {
    pub fn new(inner: Arc<dyn DriveRemote>, search: Arc<SearchService>) -> Self {
        Self {
            inner,
            search,
            tracker: StdMutex::default(),
            scope_epochs: Arc::new(Mutex::new(ScopeEpochs::new())),
            upload_refresh: Arc::new(StdMutex::default()),
            starred_reconcile: Arc::new(StdMutex::new(HashSet::new())),
            recent_server_chains: StdMutex::new(HashMap::new()),
        }
    }

    /// BRW-B20b: on the server fallback the listing itself is the only source
    /// of window membership, so a row is dropped when its (index-known) parent
    /// is already listed. Best effort by design; unknown parents are kept.
    fn filter_recent_server_roots(&self, account: &str, first_page: bool, page: &mut DrivePage) {
        let Ok(store) = self.search.store_ref() else {
            return;
        };
        let ids: Vec<String> = page.items.iter().map(|entry| entry.id.0.clone()).collect();
        let parents: HashMap<String, Option<String>> = match store.entries_by_ids(account, &ids) {
            Ok(rows) => rows
                .into_iter()
                .map(|row| (row.entry_id, row.parent_id))
                .collect(),
            Err(_) => HashMap::new(),
        };
        let mut chains = self.recent_server_chains.lock().unwrap();
        if first_page {
            chains.remove(account);
        }
        let listed = chains.entry(account.to_owned()).or_default();
        let mut kept = Vec::with_capacity(page.items.len());
        for entry in page.items.drain(..) {
            let descendant = parents
                .get(&entry.id.0)
                .and_then(|parent| parent.as_ref())
                .is_some_and(|parent| listed.contains(parent.as_str()));
            if listed.len() < RECENT_SERVER_CHAIN_MAX {
                listed.insert(entry.id.0.clone());
            }
            if !descendant {
                kept.push(entry);
            }
        }
        page.items = kept;
    }

    /// R59-B-F1: the Starred page is served from the local index, so the remote
    /// crawl runs as a background task — at most one per account, dropped
    /// silently when the session is no longer the one it started against.
    fn spawn_starred_reconcile(&self, account: &AccountScope, request: DriveFacetQuery) {
        if !self
            .starred_reconcile
            .lock()
            .unwrap()
            .insert(account.clone())
        {
            return;
        }
        let drive = Arc::clone(&self.inner);
        let search = Arc::clone(&self.search);
        let running = Arc::clone(&self.starred_reconcile);
        let account = account.clone();
        tokio::spawn(async move {
            // A failed crawl is retried on the next Starred read; nothing here
            // can surface to the view that already painted.
            let _ = crawl_remote_starred(&drive, &search, &account, request).await;
            running.lock().unwrap().remove(&account);
        });
    }
}

async fn crawl_remote_starred(
    drive: &Arc<dyn DriveRemote>,
    search: &Arc<SearchService>,
    account: &AccountScope,
    mut request: DriveFacetQuery,
) -> Result<(), DomainError> {
    request.cursor = None;
    // BRW-B09a: `reconcile_starred` clears every local star the crawl did not
    // see, so the starred crawl always reads the account's full star set.
    request.filter_category = FilterCategory::All;
    // The page already painted; let it settle before spending the API budget.
    search.sleep_ms(1_000).await;
    let Some((session_id, epoch)) = search.current_session_for(account).await else {
        return Ok(());
    };
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    loop {
        if !search.is_session_live(&session_id, epoch, account) {
            return Ok(());
        }
        let page = drive.list_facet(account, &request).await?;
        items.extend(page.items);
        let Some(next) = page.next_cursor else {
            break;
        };
        if !seen.insert(next.clone()) {
            return Err(DomainError::DriveInvalidResponse);
        }
        request.cursor = Some(next);
    }
    if !search.is_session_live(&session_id, epoch, account) {
        return Ok(());
    }
    search.reconcile_starred(account, &items)
}

impl DriveRemote for ObservedDriveRemote {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            if let Some((epoch, has_local_rows)) = query
                .cursor
                .as_deref()
                .and_then(decode_local_reconcile_cursor)
            {
                let key = (
                    account.clone(),
                    query.parent_id.as_ref().map(|id| id.0.clone()),
                );
                let now = self.search.monotonic_ms();
                let cooling = self
                    .search
                    .state
                    .lock()
                    .unwrap()
                    .reconcile_cooldowns
                    .get(&key)
                    .is_some_and(|last| now >= *last && now - *last < RECONCILE_COOLDOWN_MS);
                if cooling {
                    let (_, _, items) = self.search.local_folder(account, query)?;
                    return Ok(DrivePage {
                        items,
                        next_cursor: None,
                    });
                }
                if has_local_rows {
                    self.search.sleep_ms(FOLDER_RECONCILE_SETTLE_MS).await;
                }
                return folder_reconcile::crawl_and_reconcile(
                    &self.inner,
                    &self.search,
                    &self.scope_epochs,
                    account,
                    query,
                    epoch,
                )
                .await;
            }

            if query.cursor.is_none() {
                let lock_started = self.search.monotonic_ms();
                let epoch = self
                    .scope_epochs
                    .lock()
                    .await
                    .bump(account, query.parent_id.as_ref().map(|id| id.0.as_str()));
                let lock_ms = self.search.monotonic_ms().saturating_sub(lock_started);
                if lock_ms > 100 {
                    self.search.diag_line(format!(
                        "list stage=scope_lock parent={} wait_ms={lock_ms}",
                        if query.parent_id.is_none() {
                            "root"
                        } else {
                            "folder"
                        },
                    ));
                }
                if let Ok((coverage, has_indexed_children, items)) =
                    self.search.local_folder(account, query)
                    && (coverage.complete || has_indexed_children)
                {
                    let has_local_rows = !items.is_empty();
                    self.search.trigger_l3_for_account(account);
                    return Ok(DrivePage {
                        items,
                        next_cursor: Some(encode_local_reconcile_cursor(epoch, has_local_rows)),
                    });
                }
                self.search.trigger_l3_for_account(account);
            }
            let result = self.inner.list_directory(account, query).await;
            match &result {
                Ok(page) => {
                    let completed = self
                        .tracker
                        .lock()
                        .unwrap()
                        .record_page(account, query, page);
                    if let Some((parent_id, entries)) = completed {
                        let indexed = entries
                            .iter()
                            .map(|entry| to_indexed(entry, parent_id.as_ref()))
                            .collect();
                        let outcome = self.search.apply_changes(
                            account,
                            vec![IndexPatch::ReconcileParent {
                                parent_id: parent_id.as_ref().map(|id| id.0.clone()),
                                entries: indexed,
                            }],
                        );
                        if outcome.removed_rows > 0 {
                            self.search.mark_dirty_and_trigger_l3(account);
                        }
                        let _ = self.search.mark_folder_covered(account, parent_id.as_ref());
                    }
                }
                Err(DomainError::DriveNotFound) => {
                    if let Some(parent_id) = &query.parent_id {
                        self.search.repair_missing_entry(account, &parent_id.0);
                    }
                }
                Err(_) => {}
            }
            result
        })
    }

    fn list_facet<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveFacetQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            if query.facet == DriveFacet::Recent {
                self.search.trigger_l3_for_account(account);
                match self.search.local_facet(account, query) {
                    Ok(page) => {
                        self.search.remember_facet_page(account, query, &page);
                        return Ok(page);
                    }
                    // BRW-B17: only a local index that genuinely cannot answer
                    // (BRW-B08) falls back to the server; a storage failure is
                    // not a reason to spend a network call or hide the error.
                    Err(DomainError::UnsupportedCapability | DomainError::InvalidInput) => {}
                    Err(error) => return Err(error),
                }
            }
            if query.facet == DriveFacet::Starred {
                // BRW-B17a: page 1 and its local continuations stay local.
                let local_cursor = query
                    .cursor
                    .as_deref()
                    .is_none_or(|cursor| cursor.starts_with("s1:"));
                if local_cursor {
                    match self.search.local_facet(account, query) {
                        Ok(page) => {
                            self.search.trigger_l3_for_account(account);
                            self.search.remember_facet_page(account, query, &page);
                            if query.cursor.is_none() {
                                self.spawn_starred_reconcile(account, query.clone());
                            }
                            return Ok(page);
                        }
                        Err(DomainError::UnsupportedCapability) => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            let mut result = self.inner.list_facet(account, query).await;
            // Reached only when the local index could not answer, i.e. the server
            // fallback (BRW-B20b). The snapshot persists the filtered list because
            // filtering runs before it.
            if query.facet == DriveFacet::Recent
                && let Ok(page) = &mut result
            {
                self.filter_recent_server_roots(account, query.cursor.is_none(), page);
            }
            if let Ok(page) = &result {
                self.search.remember_facet_page(account, query, page);
                if query.facet == DriveFacet::Recent {
                    self.search.trigger_l3_for_account(account);
                }
            }
            result
        })
    }

    fn get_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async move {
            if let Ok(Some(mut detail)) = self.search.local_detail(account, id) {
                if detail.entry.kind == mypikpak_domain::drive::EntryKind::Folder {
                    let stats = self
                        .search
                        .cached_folder_stats(account, id)
                        .await
                        .ok()
                        .flatten();
                    if detail.created_at.is_some() {
                        detail.folder_stats = stats;
                        return Ok(detail);
                    }
                    let mut remote = self.inner.get_entry(account, id).await?;
                    if let Some(created_at_ms) = parse_rfc3339_utc_ms(remote.created_at.as_deref())
                    {
                        self.search.apply_changes(
                            account,
                            vec![IndexPatch::SetCreatedAt {
                                entry_id: id.0.clone(),
                                created_at_ms,
                            }],
                        );
                    }
                    if remote.folder_stats.is_none() {
                        remote.folder_stats = stats;
                    }
                    return Ok(remote);
                }
                // For files, fetch DRV-04 so add_source / source_link (params.platform / params.url)
                // are populated when opening details; backfill created_at if missing.
                let remote = match self.inner.get_entry(account, id).await {
                    Ok(remote) => remote,
                    Err(DomainError::DriveNotFound) => {
                        self.search.repair_missing_entry(account, &id.0);
                        return Err(DomainError::DriveNotFound);
                    }
                    Err(error) => return Err(error),
                };
                if detail.created_at.is_none()
                    && let Some(created_at_ms) = parse_rfc3339_utc_ms(remote.created_at.as_deref())
                {
                    self.search.apply_changes(
                        account,
                        vec![IndexPatch::SetCreatedAt {
                            entry_id: id.0.clone(),
                            created_at_ms,
                        }],
                    );
                }
                return Ok(remote);
            }
            let result = self.inner.get_entry(account, id).await;
            if matches!(result, Err(DomainError::DriveNotFound)) {
                self.search.repair_missing_entry(account, &id.0);
            }
            result
        })
    }

    fn create_folder<'a>(
        &'a self,
        account: &'a AccountScope,
        parent: Option<&'a EntryId>,
        name: &'a str,
    ) -> DriveFuture<'a, FolderCreateOutcome> {
        Box::pin(async move {
            let result = self.inner.create_folder(account, parent, name).await;
            if let Ok(FolderCreateOutcome::Created(entry)) = &result {
                self.search
                    .apply_changes(account, vec![IndexPatch::Upsert(to_indexed(entry, parent))]);
                self.search.mark_dirty_and_trigger_l3(account);
            }
            result
        })
    }

    fn rename_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
        new_name: &'a str,
    ) -> DriveFuture<'a, RenameOutcome> {
        Box::pin(async move {
            let result = self.inner.rename_entry(account, id, new_name).await;
            if let Ok(RenameOutcome::Renamed(entry)) = &result {
                self.search.apply_changes(
                    account,
                    vec![IndexPatch::Rename {
                        entry_id: entry.id.0.clone(),
                        display_name: entry.name.clone(),
                        folded_name: fold_name(&entry.name),
                        modified_at_ms: parse_rfc3339_utc_ms(entry.modified_at.as_deref()),
                    }],
                );
                self.search.mark_dirty_and_trigger_l3(account);
            }
            result
        })
    }

    fn set_starred<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        starred: bool,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            let result = self.inner.set_starred(account, ids, starred).await;
            if let Ok(items) = &result {
                let patches: Vec<IndexPatch> = items
                    .iter()
                    .filter(|item| item.outcome == MutationOutcome::Succeeded)
                    .map(|item| IndexPatch::SetStarred {
                        entry_id: item.entry_id.0.clone(),
                        starred,
                    })
                    .collect();
                if !patches.is_empty() {
                    self.search.apply_changes(account, patches);
                    self.search.mark_dirty_and_trigger_l3(account);
                }
            }
            result
        })
    }

    fn move_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            let result = self.inner.move_entries(account, ids, target).await;
            if let Ok(items) = &result {
                let target_id = target.map(|id| id.0.clone());
                let patches: Vec<IndexPatch> = items
                    .iter()
                    .filter(|item| item.outcome == MutationOutcome::Succeeded)
                    .map(|item| IndexPatch::Move {
                        entry_id: item.entry_id.0.clone(),
                        parent_id: target_id.clone(),
                        display_name: item.final_name.clone(),
                        folded_name: item.final_name.as_deref().map(fold_name),
                    })
                    .collect();
                if !patches.is_empty() {
                    self.search.apply_changes(account, patches);
                    self.search.mark_dirty_and_trigger_l3(account);
                }
            }
            result
        })
    }

    fn copy_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            let result = self.inner.copy_entries(account, ids, target).await;
            if let Ok(items) = &result
                && items
                    .iter()
                    .any(|item| item.outcome == MutationOutcome::Succeeded)
            {
                self.search.mark_dirty_and_trigger_l3(account);
            }
            result
        })
    }
}

const LOCAL_RECONCILE_CURSOR_PREFIX: &str = "lr1:";

fn encode_local_reconcile_cursor(epoch: u64, has_local_rows: bool) -> String {
    format!(
        "{LOCAL_RECONCILE_CURSOR_PREFIX}{epoch}:{}",
        u8::from(has_local_rows)
    )
}

fn decode_local_reconcile_cursor(cursor: &str) -> Option<(u64, bool)> {
    let raw = cursor.strip_prefix(LOCAL_RECONCILE_CURSOR_PREFIX)?;
    if let Some((epoch, has_rows)) = raw.split_once(':') {
        return Some((epoch.parse().ok()?, has_rows == "1"));
    }
    Some((raw.parse().ok()?, true))
}

/// Port decorator around `TrashRemote` for L1 write-through and L3 triggers
/// (M7-R3). Search failures never alter the wrapped trash result.
pub struct ObservedTrashRemote {
    inner: Arc<dyn TrashRemote>,
    search: Arc<SearchService>,
}

impl ObservedTrashRemote {
    pub fn new(inner: Arc<dyn TrashRemote>, search: Arc<SearchService>) -> Self {
        Self { inner, search }
    }
}

impl TrashRemote for ObservedTrashRemote {
    fn move_to_trash<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            let result = self.inner.move_to_trash(account, ids).await;
            if let Ok(items) = &result {
                let patches: Vec<IndexPatch> = items
                    .iter()
                    .filter(|item| item.outcome == MutationOutcome::Succeeded)
                    .map(|item| IndexPatch::Delete(item.entry_id.0.clone()))
                    .collect();
                if !patches.is_empty() {
                    self.search.apply_changes(account, patches);
                    self.search.mark_dirty_and_trigger_l3(account);
                }
            }
            result
        })
    }

    fn list_trash<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a TrashListQuery,
    ) -> TrashFuture<'a, TrashPage> {
        self.inner.list_trash(account, query)
    }

    fn restore_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> TrashFuture<'a, RestoreOutcome> {
        Box::pin(async move {
            let result = self.inner.restore_entries(account, ids, target).await;
            if let Ok(RestoreOutcome::Restored(items)) = &result
                && items
                    .iter()
                    .any(|item| item.outcome == MutationOutcome::Succeeded)
            {
                self.search.mark_dirty_and_trigger_l3(account);
            }
            result
        })
    }

    fn delete_permanently<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            let result = self.inner.delete_permanently(account, ids).await;
            if let Ok(items) = &result {
                let patches: Vec<IndexPatch> = items
                    .iter()
                    .filter(|item| item.outcome == MutationOutcome::Succeeded)
                    .map(|item| IndexPatch::Delete(item.entry_id.0.clone()))
                    .collect();
                if !patches.is_empty() {
                    self.search.apply_changes(account, patches);
                    self.search.mark_dirty_and_trigger_l3(account);
                }
            }
            result
        })
    }

    fn empty_trash<'a>(&'a self, account: &'a AccountScope) -> TrashFuture<'a, EmptyOutcome> {
        Box::pin(async move {
            let result = self.inner.empty_trash(account).await;
            if result.is_ok() {
                self.search.mark_dirty_and_trigger_l3(account);
            }
            result
        })
    }
}

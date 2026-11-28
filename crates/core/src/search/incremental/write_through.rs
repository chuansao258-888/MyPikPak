use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, DriveEntryDetail, DriveFacet, DriveFacetQuery, DriveListQuery,
        DrivePage, EntryId, FolderCreateOutcome, MutationOutcome, RenameOutcome,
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

use super::{browse_diff::BrowseTracker, reconcile_scope::ScopeEpochs};

fn to_indexed(entry: &DriveEntry, parent_id: Option<&EntryId>) -> IndexedEntry {
    IndexedEntry {
        entry_id: entry.id.0.clone(),
        parent_id: parent_id.map(|id| id.0.clone()),
        display_name: entry.name.clone(),
        folded_name: fold_name(&entry.name),
        entry_kind: entry.kind,
        category: entry.category,
        size_bytes: entry.size_bytes,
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
    inner: Arc<dyn DriveRemote>,
    search: Arc<SearchService>,
    tracker: Mutex<BrowseTracker>,
    scope_epochs: Mutex<ScopeEpochs>,
    starred_reconcile: Arc<Mutex<HashSet<String>>>,
}

impl ObservedDriveRemote {
    pub fn new(inner: Arc<dyn DriveRemote>, search: Arc<SearchService>) -> Self {
        Self {
            inner,
            search,
            tracker: Mutex::default(),
            scope_epochs: Mutex::new(ScopeEpochs::new()),
            starred_reconcile: Arc::new(Mutex::new(HashSet::new())),
        }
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

    fn reconcile_is_current(&self, account: &str, parent_id: Option<&str>, epoch: u64) -> bool {
        self.scope_epochs
            .lock()
            .unwrap()
            .is_current(account, parent_id, epoch)
    }

    /// GAP-BRW-2: a failing local read surfaces as an error (the UI keeps the
    /// open list and offers retry) instead of an empty page that wipes it.
    fn local_rows(
        &self,
        account: &AccountScope,
        query: &DriveListQuery,
    ) -> Result<Vec<DriveEntry>, DomainError> {
        self.search
            .local_folder(account, query)
            .map(|(_, _, items)| items)
    }
}

async fn crawl_remote_starred(
    drive: &Arc<dyn DriveRemote>,
    search: &Arc<SearchService>,
    account: &AccountScope,
    mut request: DriveFacetQuery,
) -> Result<(), DomainError> {
    request.cursor = None;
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
                let parent = query.parent_id.as_ref().map(|id| id.0.as_str());
                if has_local_rows {
                    self.search.sleep_ms(1_000).await;
                }
                let mut request = query.clone();
                request.cursor = None;
                let mut items = Vec::new();
                let mut seen = HashSet::new();
                let mut superseded = !self.reconcile_is_current(account, parent, epoch);
                while !superseded {
                    let page = self
                        .inner
                        .list_directory_reconcile(account, &request)
                        .await?;
                    items.extend(page.items);
                    let Some(next) = page.next_cursor else {
                        break;
                    };
                    if !seen.insert(next.clone()) {
                        return Err(DomainError::DriveInvalidResponse);
                    }
                    request.cursor = Some(next);
                    if !self.reconcile_is_current(account, parent, epoch) {
                        superseded = true;
                    }
                }
                // A partial crawl must never reconcile: `reconcile_folder` marks
                // the parent covered and deletes the children it did not see.
                // The UI replaces the list with an `lr1:` answer, so a
                // superseded crawl re-serves the folder's current local rows —
                // reconciling to the same data is a no-op; an empty page here
                // would visibly wipe an open folder.
                if superseded {
                    return Ok(DrivePage {
                        items: self.local_rows(account, query)?,
                        next_cursor: None,
                    });
                }
                mypikpak_domain::drive_sort::sort_entries(
                    &mut items,
                    query.sort_field,
                    query.sort_direction,
                    query.folders_first,
                );
                self.search
                    .reconcile_folder(account, query.parent_id.as_ref(), &items)?;
                return Ok(DrivePage {
                    items,
                    next_cursor: None,
                });
            }

            if query.cursor.is_none() {
                let epoch = self
                    .scope_epochs
                    .lock()
                    .unwrap()
                    .bump(account, query.parent_id.as_ref().map(|id| id.0.as_str()));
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
                if let Ok(page) = self.search.local_facet(account, query) {
                    return Ok(page);
                }
            }
            if query.facet == DriveFacet::Starred
                && query.cursor.is_none()
                && let Ok(page) = self.search.local_facet(account, query)
            {
                self.search.trigger_l3_for_account(account);
                self.spawn_starred_reconcile(account, query.clone());
                return Ok(page);
            }
            let result = self.inner.list_facet(account, query).await;
            if result.is_ok() && query.facet == DriveFacet::Recent {
                self.search.trigger_l3_for_account(account);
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
                        .local_folder_stats(account, id)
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

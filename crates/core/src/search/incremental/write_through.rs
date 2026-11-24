use std::sync::{Arc, Mutex};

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

use super::browse_diff::BrowseTracker;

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
}

impl ObservedDriveRemote {
    pub fn new(inner: Arc<dyn DriveRemote>, search: Arc<SearchService>) -> Self {
        Self {
            inner,
            search,
            tracker: Mutex::default(),
        }
    }
}

impl DriveRemote for ObservedDriveRemote {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move {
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
                                parent_id: parent_id.map(|id| id.0),
                                entries: indexed,
                            }],
                        );
                        if outcome.removed_rows > 0 {
                            self.search.mark_dirty_and_trigger_l3(account);
                        }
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

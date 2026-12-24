//! Audit-A fixture: a `DriveRemote` that records the query of every call and
//! emulates the provider's own category filter, so a reconcile request that still
//! carries the caller's `filter_category` visibly shrinks the listing (BRW-B03a,
//! BRW-B09a) instead of silently reconciling a partial folder.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::drive::{DriveFuture, DriveRemote};
use mypikpak_core::search::ListedEntry;
use mypikpak_domain::drive::{
    BatchItemResult, DriveEntry, DriveEntryDetail, DriveFacetQuery, DriveListQuery, DrivePage,
    EntryCategory, EntryId, EntryKind, FilterCategory, FolderCreateOutcome, RenameOutcome,
};
use mypikpak_domain::session::AccountScope;

use super::incremental::StubDriveRemote;

#[derive(Default)]
pub struct Recorded {
    pub inner: StubDriveRemote,
    pub reconcile_queries: Mutex<Vec<DriveListQuery>>,
    /// Answer per folder (`None` = root), ahead of the queued pages, for tests
    /// in which several folders reconcile at the same time.
    pub reconcile_folders: Mutex<HashMap<Option<String>, DrivePage>>,
    pub facet_queries: Mutex<Vec<DriveFacetQuery>>,
    pub reconcile_calls: AtomicUsize,
}

impl Recorded {
    pub fn queue_reconcile(&self, page: DrivePage) {
        self.inner.list_pages.lock().unwrap().push_back(Ok(page));
    }

    pub fn queue_facet(&self, page: DrivePage) {
        self.inner.facet_pages.lock().unwrap().push_back(Ok(page));
    }
}

/// Provider-side category filter, mirroring `matches_category`.
fn apply_provider_filter(items: Vec<DriveEntry>, filter: FilterCategory) -> Vec<DriveEntry> {
    items
        .into_iter()
        .filter(|item| match filter {
            FilterCategory::All => true,
            FilterCategory::Folder => item.kind == EntryKind::Folder,
            FilterCategory::Video => item.category == EntryCategory::Video,
            FilterCategory::File => item.kind == EntryKind::File,
        })
        .collect()
}

impl DriveRemote for Recorded {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.inner.list_directory(account, query)
    }

    fn list_directory_reconcile<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.reconcile_calls.fetch_add(1, Relaxed);
        self.reconcile_queries.lock().unwrap().push(query.clone());
        let parent = query.parent_id.as_ref().map(|id| id.0.clone());
        let folder = self.reconcile_folders.lock().unwrap().get(&parent).cloned();
        let page: DriveFuture<'a, DrivePage> = match folder {
            Some(page) => Box::pin(async move { Ok(page) }),
            None => self.inner.list_directory(account, query),
        };
        let filter = query.filter_category;
        Box::pin(async move {
            let page = page.await?;
            Ok(DrivePage {
                items: apply_provider_filter(page.items, filter),
                next_cursor: page.next_cursor,
            })
        })
    }

    fn list_facet<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveFacetQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.facet_queries.lock().unwrap().push(query.clone());
        let page = self.inner.list_facet(account, query);
        let filter = query.filter_category;
        Box::pin(async move {
            let page = page.await?;
            Ok(DrivePage {
                items: apply_provider_filter(page.items, filter),
                next_cursor: page.next_cursor,
            })
        })
    }

    fn get_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        self.inner.get_entry(account, id)
    }

    fn create_folder<'a>(
        &'a self,
        account: &'a AccountScope,
        parent: Option<&'a EntryId>,
        name: &'a str,
    ) -> DriveFuture<'a, FolderCreateOutcome> {
        self.inner.create_folder(account, parent, name)
    }

    fn rename_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
        new_name: &'a str,
    ) -> DriveFuture<'a, RenameOutcome> {
        self.inner.rename_entry(account, id, new_name)
    }

    fn set_starred<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        starred: bool,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        self.inner.set_starred(account, ids, starred)
    }

    fn move_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        self.inner.move_entries(account, ids, target)
    }

    fn copy_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        self.inner.copy_entries(account, ids, target)
    }
}

pub fn remote(
    recorded: &Arc<Recorded>,
    service: &Arc<mypikpak_core::search::SearchService>,
) -> Arc<mypikpak_core::search::ObservedDriveRemote> {
    Arc::new(mypikpak_core::search::ObservedDriveRemote::new(
        Arc::clone(recorded) as Arc<dyn DriveRemote>,
        Arc::clone(service),
    ))
}

pub fn entry(id: &str, name: &str, kind: EntryKind, category: EntryCategory) -> DriveEntry {
    let mut item = super::incremental::make_entry(id, name, kind, Some("2026-11-28T03:04:05Z"));
    item.category = category;
    item
}

pub fn folder(id: &str, name: &str) -> DriveEntry {
    entry(id, name, EntryKind::Folder, EntryCategory::Folder)
}

pub fn doc(id: &str, name: &str) -> DriveEntry {
    entry(id, name, EntryKind::File, EntryCategory::Doc)
}

pub fn video(id: &str, name: &str) -> DriveEntry {
    entry(id, name, EntryKind::File, EntryCategory::Video)
}

pub fn listed(item: DriveEntry, parent: Option<&str>) -> ListedEntry {
    ListedEntry {
        entry: item,
        parent_id: parent.map(|id| EntryId(id.to_owned())),
        created_at: None,
        shared: false,
        uploaded: false,
        trashed: false,
    }
}

pub fn drive_query(parent: &str, filter: FilterCategory, cursor: Option<String>) -> DriveListQuery {
    DriveListQuery {
        parent_id: Some(EntryId(parent.to_owned())),
        filter_category: filter,
        cursor,
        ..Default::default()
    }
}

pub fn sorted_ids(items: &[DriveEntry]) -> Vec<String> {
    let mut collected: Vec<String> = items.iter().map(|item| item.id.0.clone()).collect();
    collected.sort();
    collected
}

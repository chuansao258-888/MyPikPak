use std::sync::Arc;

use mypikpak_core::{
    drive::{DriveFuture, DriveRemote},
    search::{AllPage, ChildPage, SearchFuture, SearchIndexSource, SearchRemote},
    session::SessionService,
};
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntryDetail, DriveFacetQuery, DriveListQuery, DrivePage, EntryId,
        FolderCreateOutcome, RenameOutcome,
    },
    error::DomainError,
    search::{SearchFilter, SearchPage},
    session::AccountScope,
};

pub(super) struct GatedDriveRemote {
    session: Arc<SessionService>,
    inner: Arc<dyn DriveRemote>,
}

impl GatedDriveRemote {
    pub(super) fn wrap(
        session: &Arc<SessionService>,
        remote: Option<Arc<dyn DriveRemote>>,
    ) -> Option<Arc<dyn DriveRemote>> {
        remote.map(|inner| {
            Arc::new(Self {
                session: Arc::clone(session),
                inner,
            }) as Arc<dyn DriveRemote>
        })
    }
}

impl DriveRemote for GatedDriveRemote {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner.list_directory(account, query).await
        })
    }

    fn list_facet<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveFacetQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner.list_facet(account, query).await
        })
    }

    fn get_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner.get_entry(account, id).await
        })
    }

    fn create_folder<'a>(
        &'a self,
        account: &'a AccountScope,
        parent: Option<&'a EntryId>,
        name: &'a str,
    ) -> DriveFuture<'a, FolderCreateOutcome> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner.create_folder(account, parent, name).await
        })
    }

    fn rename_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
        new_name: &'a str,
    ) -> DriveFuture<'a, RenameOutcome> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner.rename_entry(account, id, new_name).await
        })
    }

    fn set_starred<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        starred: bool,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner.set_starred(account, ids, starred).await
        })
    }

    fn move_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner.move_entries(account, ids, target).await
        })
    }

    fn copy_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner.copy_entries(account, ids, target).await
        })
    }
}

pub(super) struct GatedSearchSource {
    session: Arc<SessionService>,
    inner: Arc<dyn SearchIndexSource>,
}

impl GatedSearchSource {
    pub(super) fn wrap(
        session: &Arc<SessionService>,
        source: Option<Arc<dyn SearchIndexSource>>,
    ) -> Option<Arc<dyn SearchIndexSource>> {
        source.map(|inner| {
            Arc::new(Self {
                session: Arc::clone(session),
                inner,
            }) as Arc<dyn SearchIndexSource>
        })
    }
}

impl SearchIndexSource for GatedSearchSource {
    fn list_children<'a>(
        &'a self,
        scope: &'a AccountScope,
        parent: Option<&'a EntryId>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner.list_children(scope, parent, cursor).await
        })
    }

    fn list_all<'a>(
        &'a self,
        scope: &'a AccountScope,
        page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner.list_all(scope, page_token).await
        })
    }

    fn list_changes_since<'a>(
        &'a self,
        scope: &'a AccountScope,
        sync_time: &'a str,
        page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner
                .list_changes_since(scope, sync_time, page_token)
                .await
        })
    }

    fn supports_shared(&self) -> bool {
        self.inner.supports_shared()
    }

    fn supports_uploaded(&self) -> bool {
        self.inner.supports_uploaded()
    }
}

pub(super) struct GatedSearchRemote {
    session: Arc<SessionService>,
    inner: Arc<dyn SearchRemote>,
}

impl GatedSearchRemote {
    pub(super) fn wrap(
        session: &Arc<SessionService>,
        remote: Option<Arc<dyn SearchRemote>>,
    ) -> Option<Arc<dyn SearchRemote>> {
        remote.map(|inner| {
            Arc::new(Self {
                session: Arc::clone(session),
                inner,
            }) as Arc<dyn SearchRemote>
        })
    }
}

impl SearchRemote for GatedSearchRemote {
    fn query_server_files<'a>(
        &'a self,
        account: &'a AccountScope,
        keyword: &'a str,
        filter: Option<SearchFilter>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, SearchPage> {
        Box::pin(async move {
            self.session.wait_restored().await?;
            self.inner
                .query_server_files(account, keyword, filter, cursor)
                .await
        })
    }
}

#[allow(dead_code)]
fn _assert_domain_error(_: DomainError) {}

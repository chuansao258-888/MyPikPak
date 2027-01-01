use mypikpak_domain::{
    drive::{
        DriveEntry, DriveEntryDetail, DriveEntryHead, DriveFacetQuery, DriveListQuery, DrivePage,
        EntryId, FilterCategory,
    },
    error::DomainError,
};

use super::{DriveService, FACET_OPERATION, GET_OPERATION, LIST_OPERATION, service::FacetChainKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum PageSource {
    Cached,
    LiveStrict,
    Live,
}

impl DriveService {
    /// CLI-R9: every page of a folder, live, and an unreadable row is an error.
    pub async fn list_folder_strict(
        &self,
        session_id: &str,
        folder: Option<&EntryId>,
    ) -> Result<Vec<DriveEntry>, DomainError> {
        self.list_folder_with_source(session_id, folder, PageSource::LiveStrict)
            .await
    }

    /// CLI-R9: every page of a folder, live, for reading.
    /// Unreadable rows are skipped instead of failing the listing, and internal
    /// staging names stay hidden.
    pub async fn list_folder_live(
        &self,
        session_id: &str,
        folder: Option<&EntryId>,
    ) -> Result<Vec<DriveEntry>, DomainError> {
        self.list_folder_with_source(session_id, folder, PageSource::Live)
            .await
    }

    async fn list_folder_with_source(
        &self,
        session_id: &str,
        folder: Option<&EntryId>,
        source: PageSource,
    ) -> Result<Vec<DriveEntry>, DomainError> {
        let mut query = DriveListQuery {
            parent_id: folder.cloned(),
            ..Default::default()
        };
        let mut entries = Vec::new();
        loop {
            let page = self
                .list_directory_page(session_id, query.clone(), source)
                .await?;
            entries.extend(
                page.items
                    .into_iter()
                    .filter(|entry| !mypikpak_domain::drive::is_internal_staging_name(&entry.name)),
            );
            query.cursor = page.next_cursor;
            if query.cursor.is_none() {
                return Ok(entries);
            }
        }
    }

    pub async fn list_directory(
        &self,
        expected_session_id: &str,
        query: DriveListQuery,
    ) -> Result<DrivePage, DomainError> {
        let mut page = self
            .list_directory_page(expected_session_id, query, PageSource::Cached)
            .await?;
        page.items
            .retain(|entry| !mypikpak_domain::drive::is_internal_staging_name(&entry.name));
        Ok(page)
    }

    /// Unfiltered directory listing used by internal cloud-write reconciliation,
    /// which must still observe staging entries for cleanup.
    pub async fn list_directory_raw(
        &self,
        expected_session_id: &str,
        query: DriveListQuery,
    ) -> Result<DrivePage, DomainError> {
        self.list_directory_page(expected_session_id, query, PageSource::LiveStrict)
            .await
    }

    // reuse-ignore: DriveService unfiltered directory listing over remote.list_directory with drive cursor chains; list_trash is TrashService scope-discovered listing over the trash view
    async fn list_directory_page(
        &self,
        expected_session_id: &str,
        mut query: DriveListQuery,
        source: PageSource,
    ) -> Result<DrivePage, DomainError> {
        let _fg = self.foreground_gate.enter();
        let remote = self.remote(LIST_OPERATION)?;
        if expected_session_id.trim().is_empty()
            || query
                .parent_id
                .as_ref()
                .is_some_and(|id| id.0.trim().is_empty())
            || query
                .cursor
                .as_ref()
                .is_some_and(|cursor| cursor.trim().is_empty())
            || matches!(
                (&query.parent_id, query.filter_category),
                (None, FilterCategory::File) | (Some(_), FilterCategory::Video)
            )
        {
            return Err(DomainError::InvalidInput);
        }

        let cursor = query.cursor.take();
        let scope = (query.clone(), source);
        let (epoch, account, continuation) = crate::shared::cursor_chain::with_session_cursor(
            &self.session,
            expected_session_id,
            &self.cursors,
            |chains| {
                crate::shared::sync::lock(&self.facet_cursors).select_session(expected_session_id);
                cursor
                    .as_deref()
                    .map(|cursor| chains.resolve(&scope, cursor))
                    .transpose()
            },
        )?;
        query.cursor = continuation.as_ref().map(|(_, upstream)| upstream.clone());
        let result = match source {
            PageSource::LiveStrict => remote.list_directory_live(&account, &query).await,
            PageSource::Live => remote.list_directory_reconcile(&account, &query).await,
            PageSource::Cached => remote.list_directory(&account, &query).await,
        };

        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                let mut chains = crate::shared::sync::lock(&self.cursors);
                let chain = continuation.map(|(id, _)| id);
                chains.check_live(chain)?;
                let mut page = result?;
                page.next_cursor = page
                    .next_cursor
                    .map(|upstream| chains.issue(scope, chain, None, upstream))
                    .transpose()?;
                Ok(page)
            })
    }

    /// Read-only recent/starred continuous browse with cursor chains bound to
    /// `sessionId + facet + filter + sort`, independent of directory chains
    /// (M7-D02, FE-D10).
    pub async fn list_facet(
        &self,
        expected_session_id: &str,
        mut query: DriveFacetQuery,
    ) -> Result<DrivePage, DomainError> {
        let _fg = self.foreground_gate.enter();
        let remote = self.remote(FACET_OPERATION)?;
        if expected_session_id.trim().is_empty()
            || query
                .cursor
                .as_ref()
                .is_some_and(|cursor| cursor.trim().is_empty())
        {
            return Err(DomainError::InvalidInput);
        }
        let key = FacetChainKey {
            facet: query.facet,
            filter_category: query.filter_category,
            sort_field: query.sort_field,
            sort_direction: query.sort_direction,
        };
        let cursor = query.cursor.take();
        let (epoch, account, continuation) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    crate::shared::sync::lock(&self.cursors).select_session(expected_session_id);
                    let mut chains = crate::shared::sync::lock(&self.facet_cursors);
                    chains.select_session(expected_session_id);
                    let continuation = cursor
                        .as_deref()
                        .map(|cursor| chains.resolve(&key, cursor))
                        .transpose()?;
                    Ok((epoch, account.clone(), continuation))
                })?;
        query.cursor = continuation.as_ref().map(|(_, upstream)| upstream.clone());
        let result = remote.list_facet(&account, &query).await;

        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                let mut chains = crate::shared::sync::lock(&self.facet_cursors);
                let chain = continuation.map(|(id, _)| id);
                chains.check_live(chain)?;
                let mut page = result?;
                page.items
                    .retain(|entry| !mypikpak_domain::drive::is_internal_staging_name(&entry.name));
                page.next_cursor = page
                    .next_cursor
                    .map(|upstream| chains.issue(key.clone(), chain, None, upstream))
                    .transpose()?;
                Ok(page)
            })
    }

    pub async fn get_entry(
        &self,
        expected_session_id: &str,
        id: &EntryId,
    ) -> Result<DriveEntryDetail, DomainError> {
        let _fg = self.foreground_gate.enter();
        let remote = self.remote(GET_OPERATION)?;
        if expected_session_id.trim().is_empty() || id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    crate::shared::sync::lock(&self.cursors).select_session(expected_session_id);
                    crate::shared::sync::lock(&self.facet_cursors)
                        .select_session(expected_session_id);
                    Ok((epoch, account.clone()))
                })?;
        let result = remote.get_entry(&account, id).await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| result)
    }

    /// LIB-B44: light read of one entry; one provider request, no ancestors.
    pub async fn entry_head(
        &self,
        expected_session_id: &str,
        id: &EntryId,
    ) -> Result<DriveEntryHead, DomainError> {
        let _fg = self.foreground_gate.enter();
        let remote = self.remote(GET_OPERATION)?;
        if expected_session_id.trim().is_empty() || id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    crate::shared::sync::lock(&self.cursors).select_session(expected_session_id);
                    crate::shared::sync::lock(&self.facet_cursors)
                        .select_session(expected_session_id);
                    Ok((epoch, account.clone()))
                })?;
        let result = remote.entry_head(&account, id).await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| result)
    }

    pub async fn list_folders(
        &self,
        expected_session_id: &str,
        parent_id: Option<EntryId>,
        cursor: Option<String>,
    ) -> Result<DrivePage, DomainError> {
        self.list_directory(
            expected_session_id,
            DriveListQuery {
                parent_id,
                cursor,
                filter_category: FilterCategory::Folder,
                sort_field: mypikpak_domain::drive::SortField::Name,
                sort_direction: mypikpak_domain::drive::SortDirection::Asc,
                folders_first: true,
            },
        )
        .await
    }
}

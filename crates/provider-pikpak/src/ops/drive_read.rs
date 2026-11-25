use mypikpak_core::{
    drive::DriveRemote,
    search::{AllPage, ChildPage, IndexedChild, ListedEntry, SearchFuture, SearchIndexSource},
};
use mypikpak_domain::{
    drive::{
        DriveEntryDetail, DriveFacetQuery, DriveListQuery, DrivePage, EntryId, FolderCreateOutcome,
        RenameOutcome,
    },
    error::DomainError,
    session::AccountScope,
};

use crate::ops::client::{Client, ROOT_LABEL, filters, matches_category};
use crate::sort::sort_entries;
use crate::transport::{ApiTransport, Sleeper, TokioSleeper};
use crate::wire::{FileWire, decode_detail, decode_entry};

const DIRECTORY_PAGE_SIZE: u32 = 100;
const FULL_SCAN_PAGE_SIZE: u32 = 500;
const DIRECTORY_ITEM_CAP: usize = 10_000;
const ANCESTOR_DEPTH_CAP: usize = 32;

pub struct PikPakDrive<T: ApiTransport, S: Sleeper = TokioSleeper> {
    pub(crate) client: Client<T, S>,
}

impl<T: ApiTransport> PikPakDrive<T, TokioSleeper> {
    pub fn new(transport: T) -> Self {
        Self {
            client: Client::new(transport),
        }
    }
}

impl<T: ApiTransport, S: Sleeper> PikPakDrive<T, S> {
    pub fn with_sleeper(transport: T, sleeper: S) -> Self {
        Self {
            client: Client::with_sleeper(transport, sleeper),
        }
    }

    async fn complete_directory(&self, query: &DriveListQuery) -> Result<DrivePage, DomainError> {
        let parent = query.parent_id.as_ref().map_or("", |id| id.0.as_str());
        let filter_json = filters(Some(false), None, None);
        let mut token = None;
        let mut seen = std::collections::BTreeSet::new();
        let mut raw_count = 0usize;
        let mut items = Vec::new();
        loop {
            let (files, next, _) = self
                .client
                .list_files(
                    parent,
                    DIRECTORY_PAGE_SIZE,
                    filter_json.clone(),
                    token.as_deref(),
                )
                .await?;
            raw_count += files.len();
            for file in files {
                let entry = decode_entry(&file).map_err(|_| DomainError::DriveInvalidResponse)?;
                if matches_category(entry.category, query.filter_category) {
                    items.push(entry);
                }
            }
            if raw_count >= DIRECTORY_ITEM_CAP {
                if let Some(next_token) = next {
                    return Ok(DrivePage {
                        items,
                        next_cursor: Some(next_token),
                    });
                }
                break;
            }
            match next {
                None => break,
                Some(next_token) if !seen.insert(next_token.clone()) => {
                    return Err(DomainError::DriveInvalidResponse);
                }
                Some(next_token) => token = Some(next_token),
            }
        }
        sort_entries(
            &mut items,
            query.sort_field,
            query.sort_direction,
            query.folders_first,
        );
        Ok(DrivePage {
            items,
            next_cursor: None,
        })
    }

    async fn one_directory_page(&self, query: &DriveListQuery) -> Result<DrivePage, DomainError> {
        let parent = query.parent_id.as_ref().map_or("", |id| id.0.as_str());
        let (files, next, _) = self
            .client
            .list_files(
                parent,
                DIRECTORY_PAGE_SIZE,
                filters(Some(false), None, None),
                query.cursor.as_deref(),
            )
            .await?;
        let items = files
            .iter()
            .map(decode_entry)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DomainError::DriveInvalidResponse)?;
        let items = items
            .into_iter()
            .filter(|entry| matches_category(entry.category, query.filter_category))
            .collect();
        Ok(DrivePage {
            items,
            next_cursor: next,
        })
    }

    async fn facet_page(&self, query: &DriveFacetQuery) -> Result<DrivePage, DomainError> {
        let (files, next, _) = self
            .client
            .list_files(
                "*",
                DIRECTORY_PAGE_SIZE,
                filters(Some(false), Some(query.facet), None),
                query.cursor.as_deref(),
            )
            .await?;
        let mut items = files
            .iter()
            .map(decode_entry)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DomainError::DriveInvalidResponse)?;
        items.retain(|entry| matches_category(entry.category, query.filter_category));
        sort_entries(&mut items, query.sort_field, query.sort_direction, true);
        Ok(DrivePage {
            items,
            next_cursor: next,
        })
    }

    async fn detail_with_ancestors(&self, id: &EntryId) -> Result<DriveEntryDetail, DomainError> {
        let file = self.client.fetch_file(&id.0).await?;
        let value = serde_json::to_value(&file).map_err(|_| DomainError::DriveInvalidResponse)?;
        let mut detail = decode_detail(&value).map_err(|_| DomainError::DriveInvalidResponse)?;
        let mut current = file.parent_id.clone().filter(|parent| !parent.is_empty());
        let mut visited = std::collections::BTreeSet::from([id.0.clone()]);
        let mut ancestors = Vec::new();
        for _ in 0..ANCESTOR_DEPTH_CAP {
            let Some(parent_id) = current.take() else {
                break;
            };
            if !visited.insert(parent_id.clone()) {
                break;
            }
            let parent = match self.client.fetch_file(&parent_id).await {
                Ok(parent) => parent,
                Err(DomainError::DriveNotFound | DomainError::PermissionDenied) => break,
                Err(error) => return Err(error),
            };
            ancestors.push(mypikpak_domain::drive::DriveAncestor {
                id: Some(EntryId(parent_id)),
                name: parent.name.unwrap_or_default(),
            });
            current = parent.parent_id.clone().filter(|value| !value.is_empty());
        }
        ancestors.reverse();
        ancestors.insert(
            0,
            mypikpak_domain::drive::DriveAncestor {
                id: None,
                name: ROOT_LABEL.into(),
            },
        );
        detail.location_path = ancestors;
        Ok(detail)
    }
}

fn listed_entry(file: &FileWire) -> Result<ListedEntry, DomainError> {
    Ok(ListedEntry {
        entry: decode_entry(file).map_err(|_| DomainError::DriveInvalidResponse)?,
        parent_id: file
            .parent_id
            .clone()
            .filter(|id| !id.is_empty())
            .map(EntryId),
        shared: false,
        uploaded: false,
        trashed: file.trashed.unwrap_or(false),
    })
}

impl<T: ApiTransport, S: Sleeper> DriveRemote for PikPakDrive<T, S> {
    fn list_directory<'a>(
        &'a self,
        _account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> mypikpak_core::drive::DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            if query.cursor.is_some() {
                self.one_directory_page(query).await
            } else {
                self.complete_directory(query).await
            }
        })
    }
    fn list_facet<'a>(
        &'a self,
        _account: &'a AccountScope,
        query: &'a DriveFacetQuery,
    ) -> mypikpak_core::drive::DriveFuture<'a, DrivePage> {
        Box::pin(async move { self.facet_page(query).await })
    }
    fn get_entry<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
    ) -> mypikpak_core::drive::DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async move { self.detail_with_ancestors(id).await })
    }
    fn create_folder<'a>(
        &'a self,
        _account: &'a AccountScope,
        parent: Option<&'a EntryId>,
        name: &'a str,
    ) -> mypikpak_core::drive::DriveFuture<'a, FolderCreateOutcome> {
        Box::pin(async move { self.write_create_folder(parent, name).await })
    }
    fn rename_entry<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
        new_name: &'a str,
    ) -> mypikpak_core::drive::DriveFuture<'a, RenameOutcome> {
        Box::pin(async move { self.write_rename_entry(id, new_name).await })
    }
    fn set_starred<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [EntryId],
        starred: bool,
    ) -> mypikpak_core::drive::DriveFuture<'a, Vec<mypikpak_domain::drive::BatchItemResult>> {
        Box::pin(async move { self.write_set_starred(ids, starred).await })
    }
    fn move_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> mypikpak_core::drive::DriveFuture<'a, Vec<mypikpak_domain::drive::BatchItemResult>> {
        Box::pin(async move { self.write_move_entries(ids, target).await })
    }
    fn copy_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> mypikpak_core::drive::DriveFuture<'a, Vec<mypikpak_domain::drive::BatchItemResult>> {
        Box::pin(async move { self.write_copy_entries(ids, target).await })
    }
}

impl<T: ApiTransport, S: Sleeper> SearchIndexSource for PikPakDrive<T, S> {
    fn list_children<'a>(
        &'a self,
        _scope: &'a AccountScope,
        parent: Option<&'a EntryId>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage> {
        Box::pin(async move {
            let parent = parent.map_or("", |id| id.0.as_str());
            let (files, next, _) = self
                .client
                .list_files(
                    parent,
                    DIRECTORY_PAGE_SIZE,
                    filters(Some(false), None, None),
                    cursor,
                )
                .await?;
            let items = files
                .iter()
                .map(|file| {
                    Ok(IndexedChild {
                        entry: decode_entry(file).map_err(|_| DomainError::DriveInvalidResponse)?,
                        shared: false,
                        uploaded: false,
                    })
                })
                .collect::<Result<Vec<_>, DomainError>>()?;
            Ok(ChildPage {
                items,
                next_cursor: next,
            })
        })
    }
    fn list_all<'a>(
        &'a self,
        _scope: &'a AccountScope,
        token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async move {
            let (files, next, sync) = self
                .client
                .list_files(
                    "*",
                    FULL_SCAN_PAGE_SIZE,
                    filters(Some(false), None, None),
                    token,
                )
                .await?;
            Ok(AllPage {
                items: files
                    .iter()
                    .map(listed_entry)
                    .collect::<Result<Vec<_>, _>>()?,
                next_token: next,
                sync_time: sync,
            })
        })
    }
    fn list_changes_since<'a>(
        &'a self,
        _scope: &'a AccountScope,
        sync_time: &'a str,
        token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async move {
            let (files, next, sync) = self
                .client
                .list_files(
                    "*",
                    FULL_SCAN_PAGE_SIZE,
                    filters(None, None, Some(sync_time)),
                    token,
                )
                .await?;
            Ok(AllPage {
                items: files
                    .iter()
                    .map(listed_entry)
                    .collect::<Result<Vec<_>, _>>()?,
                next_token: next,
                sync_time: sync,
            })
        })
    }
}

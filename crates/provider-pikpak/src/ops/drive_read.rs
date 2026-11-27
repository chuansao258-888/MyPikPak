use std::sync::Arc;

use mypikpak_core::{
    drive::DriveRemote,
    search::{AllPage, ChildPage, IndexedChild, ListedEntry, SearchFuture, SearchIndexSource},
};
use mypikpak_domain::{
    drive::{
        DriveEntry, DriveEntryDetail, DriveFacet, DriveFacetQuery, DriveListQuery, DrivePage,
        EntryId, FilterCategory, FolderCreateOutcome, RenameOutcome, SortDirection, SortField,
    },
    error::DomainError,
    session::AccountScope,
    time::format_rfc3339_ms_with_offset,
};

use crate::auth::{ClockSec, SystemClock};
use crate::ops::client::{Client, ROOT_LABEL, filters, filters_with_created, matches_category};
use crate::ops::share::{LocalOffset, UtcOffset};
use crate::sort::sort_entries;
use crate::transport::{ApiTransport, Sleeper, TokioSleeper};
use crate::wire::{FileWire, decode_detail, decode_entry};

const DIRECTORY_PAGE_SIZE: u32 = 100;
const FULL_SCAN_PAGE_SIZE: u32 = 500;
const DIRECTORY_ITEM_CAP: usize = 10_000;
const ANCESTOR_DEPTH_CAP: usize = 32;
const RECENT_WINDOW_SECS: u64 = 30 * 86_400;
const RECENT_CURSOR_TAG: &str = "r1";
const PIKPAK_SERVER_OFFSET_SECS: i32 = 28_800;

pub struct PikPakDrive<T: ApiTransport, S: Sleeper = TokioSleeper> {
    pub(crate) client: Client<T, S>,
    pub(crate) clock: Arc<dyn ClockSec>,
    pub(crate) local_offset: Arc<dyn LocalOffset>,
}

impl<T: ApiTransport> PikPakDrive<T, TokioSleeper> {
    pub fn new(transport: T) -> Self {
        Self {
            client: Client::new(transport),
            clock: Arc::new(SystemClock),
            local_offset: Arc::new(UtcOffset),
        }
    }
}

impl<T: ApiTransport, S: Sleeper> PikPakDrive<T, S> {
    pub fn with_sleeper(transport: T, sleeper: S) -> Self {
        Self::with_sleeper_and_clock(transport, sleeper, Arc::new(SystemClock))
    }

    pub fn with_sleeper_and_clock(transport: T, sleeper: S, clock: Arc<dyn ClockSec>) -> Self {
        Self {
            client: Client::with_sleeper(transport, sleeper),
            clock,
            local_offset: Arc::new(UtcOffset),
        }
    }

    pub fn with_local_offset(mut self, local_offset: Arc<dyn LocalOffset>) -> Self {
        self.local_offset = local_offset;
        self
    }

    async fn collect_all_pages(
        &self,
        parent: &str,
        filter_json: String,
        filter_category: FilterCategory,
        sort_field: SortField,
        sort_direction: SortDirection,
        folders_first: bool,
    ) -> Result<DrivePage, DomainError> {
        let mut token = None;
        let mut seen = std::collections::BTreeSet::new();
        let mut raw_count = 0usize;
        let mut items: Vec<DriveEntry> = Vec::new();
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
                if matches_category(entry.category, filter_category) {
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
        sort_entries(&mut items, sort_field, sort_direction, folders_first);
        Ok(DrivePage {
            items,
            next_cursor: None,
        })
    }

    async fn complete_directory(&self, query: &DriveListQuery) -> Result<DrivePage, DomainError> {
        let parent = query.parent_id.as_ref().map_or("", |id| id.0.as_str());
        self.collect_all_pages(
            parent,
            filters(Some(false), None, None),
            query.filter_category,
            query.sort_field,
            query.sort_direction,
            query.folders_first,
        )
        .await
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
        // DRV-R3: the Recent cutoff is picked once when the cursor chain opens and
        // travels inside the outgoing cursor, so a continuation re-sends the exact
        // created_time filter the server page_token was issued against.
        let (cutoff_ms, server_token) = match (query.facet == DriveFacet::Recent, &query.cursor) {
            (false, cursor) => (None, cursor.as_deref()),
            (true, None) => (Some(self.recent_cutoff_ms()), None),
            (true, Some(cursor)) => {
                let (cutoff_ms, token) = decode_recent_cursor(cursor)?;
                (Some(cutoff_ms), Some(token))
            }
        };
        let filter_json = filters_with_created(
            Some(false),
            Some(query.facet),
            None,
            cutoff_ms.map(recent_cutoff_filter).as_deref(),
        );
        if let (Some(cutoff_ms), None) = (cutoff_ms, server_token) {
            let mut page = self
                .collect_all_pages(
                    "*",
                    filter_json,
                    query.filter_category,
                    query.sort_field,
                    query.sort_direction,
                    true,
                )
                .await?;
            if let Some(token) = page.next_cursor {
                page.next_cursor = Some(encode_recent_cursor(cutoff_ms, &token));
            }
            return Ok(page);
        }
        let (files, next, _) = self
            .client
            .list_files("*", DIRECTORY_PAGE_SIZE, filter_json, server_token)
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
            next_cursor: match (cutoff_ms, next) {
                (Some(cutoff_ms), Some(token)) => Some(encode_recent_cursor(cutoff_ms, &token)),
                (_, token) => token,
            },
        })
    }

    fn recent_cutoff_ms(&self) -> i64 {
        let cutoff_secs = self.clock.now_secs().saturating_sub(RECENT_WINDOW_SECS);
        (cutoff_secs as i64).saturating_mul(1_000)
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

fn recent_cutoff_filter(cutoff_ms: i64) -> String {
    format_rfc3339_ms_with_offset(cutoff_ms, PIKPAK_SERVER_OFFSET_SECS)
}

/// DRV-R3: `r1:<cutoff_ms>:<server page_token>`. The token may itself contain
/// separators, so it is decoded as the remainder after the two fixed fields.
fn encode_recent_cursor(cutoff_ms: i64, token: &str) -> String {
    format!("{RECENT_CURSOR_TAG}:{cutoff_ms}:{token}")
}

fn decode_recent_cursor(cursor: &str) -> Result<(i64, &str), DomainError> {
    let mut fields = cursor.splitn(3, ':');
    let (Some(tag), Some(cutoff), Some(token)) = (fields.next(), fields.next(), fields.next())
    else {
        return Err(DomainError::InvalidInput);
    };
    if tag != RECENT_CURSOR_TAG || token.is_empty() {
        return Err(DomainError::InvalidInput);
    }
    let cutoff_ms = cutoff
        .parse::<i64>()
        .map_err(|_| DomainError::InvalidInput)?;
    if cutoff_ms <= 0 {
        return Err(DomainError::InvalidInput);
    }
    Ok((cutoff_ms, token))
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
            let mut items = Vec::with_capacity(files.len());
            let mut skipped_entries = 0u64;
            for file in &files {
                match listed_entry(file) {
                    Ok(item) => items.push(item),
                    Err(_) => skipped_entries += 1,
                }
            }
            Ok(AllPage {
                items,
                next_token: next,
                sync_time: sync,
                skipped_entries,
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
            let mut items = Vec::with_capacity(files.len());
            let mut skipped_entries = 0u64;
            for file in &files {
                match listed_entry(file) {
                    Ok(item) => items.push(item),
                    Err(_) => skipped_entries += 1,
                }
            }
            Ok(AllPage {
                items,
                next_token: next,
                sync_time: sync,
                skipped_entries,
            })
        })
    }
}

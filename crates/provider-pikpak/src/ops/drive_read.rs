use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use mypikpak_core::{
    drive::DriveRemote,
    search::{AllPage, ChildPage, IndexedChild, ListedEntry, SearchFuture, SearchIndexSource},
};
use mypikpak_domain::{
    drive::{
        DriveEntryDetail, DriveFacet, DriveFacetQuery, DriveListQuery, DrivePage, EntryId,
        FolderCreateOutcome, RenameOutcome,
    },
    drive_sort::sort_entries,
    error::DomainError,
    session::AccountScope,
    time::format_rfc3339_ms_with_offset,
};

use crate::auth::{ClockSec, SystemClock};
use crate::ops::client::{Client, ROOT_LABEL, filters, filters_with_created, matches_category};
use crate::ops::row_skip::{RowSkips, entries_and_reasons};
use crate::ops::share::{LocalOffset, UtcOffset};
use crate::transport::{ApiTransport, ContentTransport, SecretText, Sleeper, TokioSleeper};
use crate::wire::{FileWire, decode_detail_wire, decode_entry};

const DIRECTORY_FIRST_PAGE_SIZE: u32 = 100;
const DIRECTORY_CONTINUATION_PAGE_SIZE: u32 = 500;
const FULL_SCAN_PAGE_SIZE: u32 = 500;
const ANCESTOR_DEPTH_CAP: usize = 32;
const RECENT_WINDOW_SECS: u64 = 30 * 86_400;
const RECENT_CURSOR_TAG: &str = "r1";
const PIKPAK_SERVER_OFFSET_SECS: i32 = 28_800;

/// Operation names for the redacted `mypikpak-diag` row-skip lines (R59-B-F2).
pub(crate) const OP_LIST: &str = "drive.list.children";
pub(crate) const OP_FACET: &str = "drive.list.facet";
pub(crate) const OP_BATCH_GET: &str = "drive.entry.batch_get";
const OP_INDEX_CHILDREN: &str = "search.index.children";
const OP_INDEX_ALL: &str = "search.index.all";
const OP_INDEX_CHANGES: &str = "search.index.changes";

pub struct PikPakDrive<T: ApiTransport, S: Sleeper = TokioSleeper> {
    pub(crate) client: Client<T, S>,
    pub(crate) clock: Arc<dyn ClockSec>,
    pub(crate) local_offset: Arc<dyn LocalOffset>,
    pub(crate) content: Option<Arc<dyn ContentTransport>>,
    pub(crate) thumbnail_links: Mutex<HashMap<(AccountScope, String), CachedThumbnailLink>>,
    pub(crate) row_skips: RowSkips,
}

pub(crate) struct CachedThumbnailLink {
    pub(crate) url: SecretText,
    pub(crate) expires_at: Option<String>,
}

impl<T: ApiTransport> PikPakDrive<T, TokioSleeper> {
    pub fn new(transport: T) -> Self {
        Self {
            client: Client::new(transport),
            clock: Arc::new(SystemClock),
            local_offset: Arc::new(UtcOffset),
            content: None,
            thumbnail_links: Mutex::new(HashMap::new()),
            row_skips: RowSkips::default(),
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
            content: None,
            thumbnail_links: Mutex::new(HashMap::new()),
            row_skips: RowSkips::default(),
        }
    }

    pub fn with_local_offset(mut self, local_offset: Arc<dyn LocalOffset>) -> Self {
        self.local_offset = local_offset;
        self
    }

    pub fn with_content(mut self, content: Arc<dyn ContentTransport>) -> Self {
        self.content = Some(content);
        self
    }

    pub(crate) fn harvest_thumbnail_links(&self, account: &AccountScope, files: &[FileWire]) {
        const LINK_CAP: usize = 2_048;
        let mut cache = self.thumbnail_links.lock().unwrap();
        for file in files {
            let (Some(id), Some(url)) = (file.id.as_ref(), file.thumbnail_link.as_ref()) else {
                continue;
            };
            let expires_at = url
                .split(['?', '&'])
                .find_map(|part| part.strip_prefix("expire="))
                .map(str::to_owned);
            let key = (account.clone(), id.clone());
            if cache.len() >= LINK_CAP
                && !cache.contains_key(&key)
                && let Some(oldest) = cache.keys().next().cloned()
            {
                cache.remove(&oldest);
            }
            cache.insert(
                key,
                CachedThumbnailLink {
                    url: SecretText::new(url),
                    expires_at,
                },
            );
        }
    }

    #[doc(hidden)]
    pub fn harvested_thumbnail_for_test(&self, entry_id: &str) -> Option<Option<String>> {
        self.thumbnail_links
            .lock()
            .unwrap()
            .iter()
            .find(|((_, id), _)| id == entry_id)
            .map(|(_, link)| link.expires_at.clone())
    }

    /// Redacted row-skip diagnostics for `operation`: total skipped rows and
    /// the union of their field-level reasons.
    #[doc(hidden)]
    pub fn rows_skipped_for_test(&self, operation: &str) -> Option<(u64, String)> {
        self.row_skips.peek(operation)
    }

    async fn one_directory_page(
        &self,
        account: &AccountScope,
        query: &DriveListQuery,
    ) -> Result<DrivePage, DomainError> {
        let parent = query.parent_id.as_ref().map_or("", |id| id.0.as_str());
        let rows = self
            .client
            .list_files_rows(
                parent,
                if query.cursor.is_none() {
                    DIRECTORY_FIRST_PAGE_SIZE
                } else {
                    DIRECTORY_CONTINUATION_PAGE_SIZE
                },
                filters(Some(false), None, None),
                query.cursor.as_deref(),
            )
            .await?;
        self.harvest_thumbnail_links(account, &rows.files);
        let (files, rejected) = entries_and_reasons(&rows.files, rows.rejected);
        self.row_skips.record(OP_LIST, &rejected);
        let items = files
            .into_iter()
            .filter(|entry| matches_category(entry.category, query.filter_category))
            .collect();
        Ok(DrivePage {
            items,
            next_cursor: rows.next,
        })
    }

    async fn facet_page(
        &self,
        account: &AccountScope,
        query: &DriveFacetQuery,
    ) -> Result<DrivePage, DomainError> {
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
        let rows = self
            .client
            .list_files_rows(
                "*",
                if query.cursor.is_none() {
                    DIRECTORY_FIRST_PAGE_SIZE
                } else {
                    DIRECTORY_CONTINUATION_PAGE_SIZE
                },
                filter_json,
                server_token,
            )
            .await?;
        self.harvest_thumbnail_links(account, &rows.files);
        let (files, rejected) = entries_and_reasons(&rows.files, rows.rejected);
        self.row_skips.record(OP_FACET, &rejected);
        let mut items = files;
        items.retain(|entry| matches_category(entry.category, query.filter_category));
        sort_entries(&mut items, query.sort_field, query.sort_direction, true);
        Ok(DrivePage {
            items,
            next_cursor: match (cutoff_ms, rows.next) {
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
        let mut current = file.parent_id.clone().filter(|parent| !parent.is_empty());
        let mut detail = decode_detail_wire(file).map_err(|_| DomainError::DriveInvalidResponse)?;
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

fn listed_entry(file: &FileWire) -> Result<ListedEntry, &'static str> {
    Ok(ListedEntry {
        entry: decode_entry(file).map_err(|error| error.reason())?,
        parent_id: file
            .parent_id
            .clone()
            .filter(|id| !id.is_empty())
            .map(EntryId),
        created_at: file.created_time.clone(),
        shared: false,
        uploaded: false,
        trashed: file.trashed.unwrap_or(false),
    })
}

impl<T: ApiTransport, S: Sleeper> DriveRemote for PikPakDrive<T, S> {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> mypikpak_core::drive::DriveFuture<'a, DrivePage> {
        Box::pin(async move { self.one_directory_page(account, query).await })
    }
    fn list_directory_reconcile<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> mypikpak_core::drive::DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            let parent = query.parent_id.as_ref().map_or("", |id| id.0.as_str());
            let rows = self
                .client
                .list_files_rows(
                    parent,
                    DIRECTORY_CONTINUATION_PAGE_SIZE,
                    filters(Some(false), None, None),
                    query.cursor.as_deref(),
                )
                .await?;
            self.harvest_thumbnail_links(account, &rows.files);
            let (files, rejected) = entries_and_reasons(&rows.files, rows.rejected);
            self.row_skips.record(OP_LIST, &rejected);
            let mut items = files;
            items.retain(|entry| matches_category(entry.category, query.filter_category));
            sort_entries(
                &mut items,
                query.sort_field,
                query.sort_direction,
                query.folders_first,
            );
            Ok(DrivePage {
                items,
                next_cursor: rows.next,
            })
        })
    }
    fn list_facet<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveFacetQuery,
    ) -> mypikpak_core::drive::DriveFuture<'a, DrivePage> {
        Box::pin(async move { self.facet_page(account, query).await })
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
        scope: &'a AccountScope,
        parent: Option<&'a EntryId>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage> {
        Box::pin(async move {
            let parent = parent.map_or("", |id| id.0.as_str());
            let rows = self
                .client
                .list_files_rows(
                    parent,
                    DIRECTORY_CONTINUATION_PAGE_SIZE,
                    filters(Some(false), None, None),
                    cursor,
                )
                .await?;
            self.harvest_thumbnail_links(scope, &rows.files);
            let mut items = Vec::with_capacity(rows.files.len());
            let mut rejected = rows.rejected;
            for file in &rows.files {
                match decode_entry(file) {
                    Ok(entry) => items.push(IndexedChild {
                        entry,
                        created_at: file.created_time.clone(),
                        shared: false,
                        uploaded: false,
                    }),
                    Err(error) => rejected.push(error.reason()),
                }
            }
            self.row_skips.record(OP_INDEX_CHILDREN, &rejected);
            Ok(ChildPage {
                items,
                next_cursor: rows.next,
            })
        })
    }
    fn list_all<'a>(
        &'a self,
        scope: &'a AccountScope,
        token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async move {
            let rows = self
                .client
                .list_files_rows(
                    "*",
                    FULL_SCAN_PAGE_SIZE,
                    filters(Some(false), None, None),
                    token,
                )
                .await?;
            self.harvest_thumbnail_links(scope, &rows.files);
            let mut items = Vec::with_capacity(rows.files.len());
            let mut rejected = rows.rejected;
            let mut skipped_entries = 0u64;
            for file in &rows.files {
                match listed_entry(file) {
                    Ok(item) => items.push(item),
                    Err(reason) => {
                        skipped_entries += 1;
                        rejected.push(reason);
                    }
                }
            }
            self.row_skips.record(OP_INDEX_ALL, &rejected);
            Ok(AllPage {
                items,
                next_token: rows.next,
                sync_time: rows.sync_time,
                skipped_entries,
            })
        })
    }
    fn list_changes_since<'a>(
        &'a self,
        scope: &'a AccountScope,
        sync_time: &'a str,
        token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async move {
            let rows = self
                .client
                .list_files_rows(
                    "*",
                    FULL_SCAN_PAGE_SIZE,
                    filters(None, None, Some(sync_time)),
                    token,
                )
                .await?;
            self.harvest_thumbnail_links(scope, &rows.files);
            let mut items = Vec::with_capacity(rows.files.len());
            let mut rejected = rows.rejected;
            let mut skipped_entries = 0u64;
            for file in &rows.files {
                match listed_entry(file) {
                    Ok(item) => items.push(item),
                    Err(reason) => {
                        skipped_entries += 1;
                        rejected.push(reason);
                    }
                }
            }
            self.row_skips.record(OP_INDEX_CHANGES, &rejected);
            Ok(AllPage {
                items,
                next_token: rows.next,
                sync_time: rows.sync_time,
                skipped_entries,
            })
        })
    }
}

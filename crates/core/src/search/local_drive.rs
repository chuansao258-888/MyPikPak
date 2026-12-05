use std::collections::{HashMap, VecDeque};

use mypikpak_domain::{
    drive::{
        DriveAncestor, DriveEntry, DriveEntryDetail, DriveFacet, DriveFacetQuery, DriveListQuery,
        DrivePage, EntryCategory, EntryId, FilterCategory, FolderStats,
    },
    drive_sort::sort_entries,
    error::DomainError,
    session::AccountScope,
    time::format_rfc3339_utc_ms,
};

const DEFAULT_FOLDER_STATS_MAX_ROWS: u64 = 2_000_000;
const DEFAULT_FOLDER_STATS_TIMEOUT_MS: u64 = 3_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderPreviewItem {
    pub entry_id: String,
    pub category: EntryCategory,
    pub modified_at: Option<String>,
}

use super::{
    SearchService,
    ports::{FolderCoverage, IndexPatch, IndexedEntry},
};

const LOCAL_FOLDER_FIRST_PAGE: usize = 200;
const LOCAL_FOLDER_NEXT_PAGE: usize = 400;
const RECENT_WINDOW_MS: i64 = 30 * 86_400 * 1_000;
const LOCAL_FACET_FIRST_PAGE: usize = 100;
const LOCAL_FACET_NEXT_PAGE: usize = 500;

struct FolderChain {
    session: String,
    account: AccountScope,
    query: DriveListQuery,
    generation: Option<i64>,
    ids: Vec<String>,
}

#[derive(Default)]
pub(super) struct FolderSnapshots {
    next: u64,
    chains: HashMap<u64, FolderChain>,
    order: VecDeque<u64>,
}

impl SearchService {
    pub fn local_folder_page_for_session(
        &self,
        expected_session_id: &str,
        query: &DriveListQuery,
    ) -> Result<DrivePage, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let generation = self.selected_index_generation(&account);
        let mut key = query.clone();
        key.cursor = None;
        if let Some(cursor) = &query.cursor {
            let parts: Vec<_> = cursor.split(':').collect();
            let (chain_id, offset) = match parts.as_slice() {
                ["lf1", chain, offset] => (
                    chain
                        .parse::<u64>()
                        .map_err(|_| DomainError::InvalidCursor)?,
                    offset
                        .parse::<usize>()
                        .map_err(|_| DomainError::InvalidCursor)?,
                ),
                _ => return Err(DomainError::InvalidCursor),
            };
            let (ids, total) = {
                let mut state = self.state.lock().unwrap();
                let snapshots = &mut state.folder_chains;
                let chain = snapshots
                    .chains
                    .get(&chain_id)
                    .ok_or(DomainError::InvalidCursor)?;
                if chain.session != expected_session_id
                    || chain.account != account
                    || chain.query != key
                    || chain.generation != generation
                    || offset >= chain.ids.len()
                {
                    return Err(DomainError::InvalidCursor);
                }
                let total = chain.ids.len();
                let ids = chain.ids
                    [offset..offset.saturating_add(LOCAL_FOLDER_NEXT_PAGE).min(total)]
                    .to_vec();
                snapshots.order.retain(|id| *id != chain_id);
                snapshots.order.push_back(chain_id);
                (ids, total)
            };
            let mut rows: HashMap<_, _> = self
                .store_ref()?
                .entries_by_ids(&account, &ids)?
                .into_iter()
                .map(|row| (row.entry_id.clone(), row))
                .collect();
            let items = ids
                .iter()
                .filter_map(|id| rows.remove(id))
                .map(row_to_entry)
                .collect();
            let end = offset + ids.len();
            return Ok(DrivePage {
                items,
                next_cursor: (end < total).then(|| format!("lf1:{chain_id}:{end}")),
            });
        }
        let (_, _, mut items) = self.local_folder(&account, query)?;
        if items.len() <= LOCAL_FOLDER_FIRST_PAGE {
            return Ok(DrivePage {
                items,
                next_cursor: None,
            });
        }
        let ids = items.iter().map(|item| item.id.0.clone()).collect();
        let chain_id = {
            let mut state = self.state.lock().unwrap();
            let snapshots = &mut state.folder_chains;
            snapshots.next += 1;
            let id = snapshots.next;
            snapshots.chains.insert(
                id,
                FolderChain {
                    session: expected_session_id.to_owned(),
                    account,
                    query: key,
                    generation,
                    ids,
                },
            );
            snapshots.order.push_back(id);
            if snapshots.order.len() > 8
                && let Some(oldest) = snapshots.order.pop_front()
            {
                snapshots.chains.remove(&oldest);
            }
            id
        };
        items.truncate(LOCAL_FOLDER_FIRST_PAGE);
        Ok(DrivePage {
            items,
            next_cursor: Some(format!("lf1:{chain_id}:{LOCAL_FOLDER_FIRST_PAGE}")),
        })
    }

    pub fn local_facet_page_for_session(
        &self,
        expected_session_id: &str,
        query: &DriveFacetQuery,
    ) -> Result<DrivePage, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let page = self.local_facet(&account, query)?;
        self.remember_facet_page(&account, query, &page);
        Ok(page)
    }

    pub(crate) fn local_facet(
        &self,
        account: &AccountScope,
        query: &DriveFacetQuery,
    ) -> Result<DrivePage, DomainError> {
        if query.facet == DriveFacet::Recent
            && !self.store_ref()?.recent_created_at_complete(account)?
        {
            return Err(DomainError::UnsupportedCapability);
        }
        if self.store_ref()?.supports_facet_paging() {
            return self.local_facet_sql(account, query);
        }
        let is_recent = query.facet == DriveFacet::Recent;
        let (cutoff, offset, chain_id) = if is_recent {
            match query.cursor.as_deref() {
                None => (self.now_ms().saturating_sub(RECENT_WINDOW_MS), 0usize, None),
                Some(cursor) => decode_local_recent_cursor(cursor)?,
            }
        } else {
            (0, 0, None)
        };
        let limit = if offset == 0 {
            LOCAL_FACET_FIRST_PAGE
        } else {
            LOCAL_FACET_NEXT_PAGE
        };
        if let Some(chain_id) = chain_id
            && let Some(page) = self.recent_chain_page(account, chain_id, cutoff, offset, limit)?
        {
            // BRW-B08a: page 1 already filtered and sorted the whole window, so
            // this page loads only its own slice of entry ids.
            return Ok(page);
        }
        let mut items: Vec<DriveEntry> = self
            .store_ref()?
            .facet_entries(account, query.facet, is_recent.then_some(cutoff))?
            .into_iter()
            .map(row_to_entry)
            .collect();
        filter_entries(&mut items, query.filter_category);
        sort_entries(&mut items, query.sort_field, query.sort_direction, true);
        if !is_recent {
            return Ok(DrivePage {
                items,
                next_cursor: None,
            });
        }
        let total = items.len();
        let chain = self.remember_recent_chain(
            account,
            items.iter().map(|entry| entry.id.0.clone()).collect(),
        );
        let end = offset.saturating_add(limit).min(total);
        let next_cursor = (end < total).then(|| encode_local_recent_cursor(cutoff, end, chain));
        Ok(DrivePage {
            items: items.into_iter().skip(offset).take(limit).collect(),
            next_cursor,
        })
    }

    /// BRW-B17 / BRW-B17a: both facets page in SQL with one bounded query per
    /// page, so page 1 never materialises the whole match set. The cursor
    /// carries the offset and the generation page 1 observed; a generation
    /// change rejects the continuation instead of silently re-ordering.
    fn local_facet_sql(
        &self,
        account: &AccountScope,
        query: &DriveFacetQuery,
    ) -> Result<DrivePage, DomainError> {
        let is_recent = query.facet == DriveFacet::Recent;
        let (cutoff, offset, expected_generation) = match query.cursor.as_deref() {
            None => (
                if is_recent {
                    self.now_ms().saturating_sub(RECENT_WINDOW_MS)
                } else {
                    0
                },
                0usize,
                None,
            ),
            Some(cursor) => {
                let (cutoff, offset, generation) = decode_local_facet_cursor(cursor, query.facet)?;
                (cutoff, offset, Some(generation))
            }
        };
        let limit = if offset == 0 {
            LOCAL_FACET_FIRST_PAGE
        } else {
            LOCAL_FACET_NEXT_PAGE
        };
        let page = self.store_ref()?.facet_page(
            account,
            &super::ports::FacetPageRequest {
                facet: query.facet,
                created_after_ms: is_recent.then_some(cutoff),
                filter_category: query.filter_category,
                sort_field: query.sort_field,
                sort_direction: query.sort_direction,
                offset,
                limit,
                expected_generation,
            },
        )?;
        let generation = page.generation.unwrap_or_default();
        let items: Vec<DriveEntry> = page.rows.into_iter().map(row_to_entry).collect();
        let end = offset.saturating_add(items.len());
        let next_cursor = page
            .has_more
            .then(|| encode_local_facet_cursor(query.facet, cutoff, end, generation));
        Ok(DrivePage { items, next_cursor })
    }

    pub(crate) fn reconcile_starred(
        &self,
        account: &AccountScope,
        entries: &[DriveEntry],
    ) -> Result<(), DomainError> {
        let existing = self
            .store_ref()?
            .facet_entries(account, DriveFacet::Starred, None)?;
        let seen: std::collections::HashSet<&str> =
            entries.iter().map(|entry| entry.id.0.as_str()).collect();
        let mut patches: Vec<IndexPatch> = existing
            .into_iter()
            .filter(|row| !seen.contains(row.entry_id.as_str()))
            .map(|row| IndexPatch::SetStarred {
                entry_id: row.entry_id,
                starred: false,
            })
            .collect();
        for entry in entries {
            if self.store_ref()?.entry(account, &entry.id.0)?.is_some() {
                patches.push(IndexPatch::SetStarred {
                    entry_id: entry.id.0.clone(),
                    starred: true,
                });
            } else {
                patches.push(IndexPatch::Upsert(IndexedEntry {
                    width: entry.width,
                    height: entry.height,
                    entry_id: entry.id.0.clone(),
                    parent_id: None,
                    display_name: entry.name.clone(),
                    folded_name: super::fold::fold_name(&entry.name),
                    entry_kind: entry.kind,
                    category: entry.category,
                    size_bytes: entry.size_bytes,
                    content_hash: entry.content_hash.clone(),
                    modified_at_ms: mypikpak_domain::time::parse_rfc3339_utc_ms(
                        entry.modified_at.as_deref(),
                    ),
                    created_at_ms: mypikpak_domain::time::parse_rfc3339_utc_ms(
                        entry.created_at.as_deref(),
                    ),
                    starred: true,
                    shared: None,
                    uploaded: None,
                }));
            }
        }
        self.apply_changes(account, patches);
        Ok(())
    }
    pub(crate) fn local_folder(
        &self,
        account: &AccountScope,
        query: &DriveListQuery,
    ) -> Result<(FolderCoverage, bool, Vec<DriveEntry>), DomainError> {
        let store = self.store_ref()?;
        let parent = query.parent_id.as_ref().map(|id| id.0.as_str());
        let coverage = store.folder_coverage(account, parent)?;
        let rows = store.children(account, parent)?;
        let has_indexed_children = !rows.is_empty();
        let mut items = rows.into_iter().map(row_to_entry).collect();
        filter_entries(&mut items, query.filter_category);
        sort_entries(
            &mut items,
            query.sort_field,
            query.sort_direction,
            query.folders_first,
        );
        Ok((coverage, has_indexed_children, items))
    }

    pub(crate) async fn sleep_ms(&self, milliseconds: u32) {
        self.clock.sleep(milliseconds).await;
    }

    pub(crate) fn reconcile_folder(
        &self,
        account: &AccountScope,
        parent_id: Option<&EntryId>,
        entries: &[DriveEntry],
        epoch_before: u64,
    ) -> Result<bool, DomainError> {
        let _gate = self.mutation_gate.lock().unwrap();
        {
            let state = self.state.lock().unwrap();
            if state.mutation_epoch != epoch_before || state.activations_in_flight != 0 {
                return Ok(false);
            }
        }
        let indexed = entries
            .iter()
            .map(|entry| IndexedEntry {
                width: entry.width,
                height: entry.height,
                entry_id: entry.id.0.clone(),
                parent_id: parent_id.map(|id| id.0.clone()),
                display_name: entry.name.clone(),
                folded_name: super::fold::fold_name(&entry.name),
                entry_kind: entry.kind,
                category: entry.category,
                size_bytes: entry.size_bytes,
                content_hash: entry.content_hash.clone(),
                modified_at_ms: mypikpak_domain::time::parse_rfc3339_utc_ms(
                    entry.modified_at.as_deref(),
                ),
                created_at_ms: mypikpak_domain::time::parse_rfc3339_utc_ms(
                    entry.created_at.as_deref(),
                ),
                starred: entry.starred,
                shared: None,
                uploaded: None,
            })
            .collect();
        self.apply_changes_under_gate(
            account,
            vec![IndexPatch::ReconcileParent {
                parent_id: parent_id.map(|id| id.0.clone()),
                entries: indexed,
            }],
            None,
        )?;
        self.store_ref()?.mark_folder_coverage(
            account,
            parent_id.map(|id| id.0.as_str()),
            true,
            Some(self.now_ms()),
        )?;
        let mut state = self.state.lock().unwrap();
        if state.mutation_epoch != epoch_before.wrapping_add(2) || state.activations_in_flight != 0
        {
            return Ok(true);
        }
        if state.reconcile_cooldowns.len() >= 256 {
            state.reconcile_cooldowns.clear();
        }
        state.reconcile_cooldowns.insert(
            (account.clone(), parent_id.map(|id| id.0.clone())),
            self.monotonic_ms(),
        );
        Ok(true)
    }

    pub(crate) fn mark_folder_covered(
        &self,
        account: &AccountScope,
        parent_id: Option<&EntryId>,
    ) -> Result<(), DomainError> {
        self.store_ref()?.mark_folder_coverage(
            account,
            parent_id.map(|id| id.0.as_str()),
            true,
            Some(self.now_ms()),
        )
    }

    pub(crate) fn local_detail(
        &self,
        account: &AccountScope,
        id: &EntryId,
    ) -> Result<Option<DriveEntryDetail>, DomainError> {
        let store = self.store_ref()?;
        let Some(row) = store.entry(account, &id.0)? else {
            return Ok(None);
        };
        let created_at = row.created_at_ms.map(format_rfc3339_utc_ms);
        let mut current = row.parent_id.clone();
        let entry = row_to_entry(row);
        let mut ancestors = Vec::new();
        let mut seen = std::collections::HashSet::from([id.0.clone()]);
        for _ in 0..32 {
            let Some(parent_id) = current.take() else {
                break;
            };
            if !seen.insert(parent_id.clone()) {
                break;
            }
            let Some(parent) = store.entry(account, &parent_id)? else {
                return Ok(None);
            };
            current = parent.parent_id.clone();
            ancestors.push(DriveAncestor {
                id: Some(EntryId(parent.entry_id)),
                name: parent.display_name,
            });
        }
        ancestors.reverse();
        ancestors.insert(
            0,
            DriveAncestor {
                id: None,
                name: "全部文件".into(),
            },
        );
        Ok(Some(DriveEntryDetail {
            entry,
            location_path: ancestors,
            created_at,
            folder_stats: None,
            add_source: None,
            source_link: None,
        }))
    }

    /// DRV-04 `localOnly` read: the local mirror's location path without the
    /// remote fill, so opening a folder from search never waits for network.
    pub fn local_detail_for_session(
        &self,
        expected_session_id: &str,
        entry_id: &str,
    ) -> Result<DriveEntryDetail, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(account.to_owned())
                })?;
        self.local_detail(&account, &EntryId(entry_id.to_string()))?
            .ok_or(DomainError::DriveNotFound)
    }

    pub(crate) async fn cached_folder_stats(
        &self,
        account: &AccountScope,
        folder_id: &EntryId,
    ) -> Result<Option<FolderStats>, DomainError> {
        let epoch_before = self.state.lock().unwrap().mutation_epoch;
        let Some(generation) = self.selected_index_generation(account) else {
            return self.local_folder_stats(account, folder_id).await;
        };
        let key = (account.clone(), generation, folder_id.0.clone());
        {
            let state = self.state.lock().unwrap();
            if state.mutation_epoch == epoch_before
                && state.activations_in_flight == 0
                && let Some(stats) = state.stats_cache.get(&key)
            {
                return Ok(Some(stats.clone()));
            }
        }
        let result = self.local_folder_stats(account, folder_id).await?;
        if let Some(stats) = &result {
            let mut state = self.state.lock().unwrap();
            if state.mutation_epoch == epoch_before && state.activations_in_flight == 0 {
                if state.stats_cache.len() >= 256 {
                    state.stats_cache.clear();
                }
                state.stats_cache.insert(key, stats.clone());
            }
        }
        Ok(result)
    }

    pub(crate) async fn local_folder_stats(
        &self,
        account: &AccountScope,
        folder_id: &EntryId,
    ) -> Result<Option<FolderStats>, DomainError> {
        let store = self.store_ref()?.clone();
        let account = account.clone();
        let folder_id = folder_id.0.clone();
        tokio::task::spawn_blocking(move || {
            store.folder_stats(
                &account,
                &folder_id,
                DEFAULT_FOLDER_STATS_MAX_ROWS,
                DEFAULT_FOLDER_STATS_TIMEOUT_MS,
            )
        })
        .await
        .map_err(|_| DomainError::StorageFailed)?
    }

    /// Returns up to 3 media children per folder from the local index only
    /// (zero network calls). Folders absent from the index or without media
    /// children are omitted so callers fall back to the folder icon.
    pub fn folder_previews(
        &self,
        expected_session_id: &str,
        folder_ids: &[EntryId],
    ) -> HashMap<String, Vec<FolderPreviewItem>> {
        const MAX_PREVIEW_TILES: usize = 3;
        let mut out = HashMap::new();
        if folder_ids.is_empty() {
            return out;
        }
        let Ok(account) =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(account.to_owned())
                })
        else {
            return out;
        };
        let Ok(store) = self.store_ref() else {
            return out;
        };
        let folder_ids: Vec<String> = folder_ids.iter().map(|id| id.0.clone()).collect();
        let Ok(rows) = store.preview_children(&account, &folder_ids, MAX_PREVIEW_TILES) else {
            return out;
        };
        for (parent_id, row) in rows {
            out.entry(parent_id)
                .or_insert_with(Vec::new)
                .push(FolderPreviewItem {
                    entry_id: row.entry_id,
                    category: row.category,
                    modified_at: row.modified_at_ms.map(format_rfc3339_utc_ms),
                });
        }
        out
    }
}

/// Opaque Local Recent cursor: window cutoff, next offset and the BRW-B08a
/// chain id of the snapshot that ordered this list (`0` = no snapshot).
pub(crate) fn encode_local_recent_cursor(
    cutoff_ms: i64,
    offset: usize,
    chain_id: Option<u64>,
) -> String {
    let chain_id = chain_id.unwrap_or(0);
    format!("r1:{cutoff_ms}:local:{offset}:{chain_id}")
}

fn decode_local_recent_cursor(cursor: &str) -> Result<(i64, usize, Option<u64>), DomainError> {
    let mut fields = cursor.split(':');
    match (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) {
        (Some("r1"), Some(cutoff), Some("local"), Some(offset), chain, None) => Ok((
            cutoff.parse().map_err(|_| DomainError::InvalidInput)?,
            offset.parse().map_err(|_| DomainError::InvalidInput)?,
            chain
                .and_then(|chain| chain.parse::<u64>().ok())
                .filter(|&chain| chain != 0),
        )),
        _ => Err(DomainError::InvalidInput),
    }
}

/// BRW-B17 SQL facet cursor: next offset plus the generation page 1 observed.
/// `UnsupportedCapability` means "not one of our local cursors" so the caller
/// may fall back to the server, rather than a malformed local cursor.
fn encode_local_facet_cursor(
    facet: DriveFacet,
    cutoff_ms: i64,
    offset: usize,
    generation: i64,
) -> String {
    match facet {
        DriveFacet::Recent => format!("r1:{cutoff_ms}:local:{offset}:{generation}"),
        DriveFacet::Starred => format!("s1:{offset}:{generation}"),
    }
}

fn decode_local_facet_cursor(
    cursor: &str,
    facet: DriveFacet,
) -> Result<(i64, usize, i64), DomainError> {
    let generation = |value: &str| {
        value
            .parse::<i64>()
            .ok()
            .filter(|generation| *generation > 0)
            .ok_or(DomainError::UnsupportedCapability)
    };
    match facet {
        DriveFacet::Recent => {
            let mut fields = cursor.split(':');
            match (
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
            ) {
                (
                    Some("r1"),
                    Some(cutoff),
                    Some("local"),
                    Some(offset),
                    Some(generation_value),
                    None,
                ) => Ok((
                    cutoff
                        .parse()
                        .map_err(|_| DomainError::UnsupportedCapability)?,
                    offset
                        .parse()
                        .map_err(|_| DomainError::UnsupportedCapability)?,
                    generation(generation_value)?,
                )),
                _ => Err(DomainError::UnsupportedCapability),
            }
        }
        DriveFacet::Starred => {
            let mut fields = cursor.split(':');
            match (fields.next(), fields.next(), fields.next(), fields.next()) {
                (Some("s1"), Some(offset), Some(generation_value), None) => Ok((
                    0,
                    offset
                        .parse()
                        .map_err(|_| DomainError::UnsupportedCapability)?,
                    generation(generation_value)?,
                )),
                _ => Err(DomainError::UnsupportedCapability),
            }
        }
    }
}

pub(crate) fn row_to_entry(row: super::ports::IndexedRow) -> DriveEntry {
    DriveEntry {
        width: row.width,
        height: row.height,
        id: EntryId(row.entry_id),
        name: row.display_name,
        kind: row.entry_kind,
        category: row.category,
        size_bytes: row.size_bytes,
        content_hash: row.content_hash,
        modified_at: row.modified_at_ms.map(format_rfc3339_utc_ms),
        created_at: row.created_at_ms.map(format_rfc3339_utc_ms),
        starred: row.starred,
    }
}

pub(crate) fn filter_entries(items: &mut Vec<DriveEntry>, filter: FilterCategory) {
    items.retain(|entry| match filter {
        FilterCategory::All => true,
        FilterCategory::Folder => entry.kind == mypikpak_domain::drive::EntryKind::Folder,
        FilterCategory::Video => entry.category == mypikpak_domain::drive::EntryCategory::Video,
        FilterCategory::File => entry.kind == mypikpak_domain::drive::EntryKind::File,
    });
}

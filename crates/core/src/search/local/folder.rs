use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use mypikpak_domain::{
    drive::{DriveEntry, DriveListQuery, DrivePage, EntryCategory, EntryId, FolderStats},
    drive_sort::sort_entries,
    error::DomainError,
    session::AccountScope,
    time::format_rfc3339_utc_ms,
};

use crate::search::{
    SearchService,
    drive_changes::{only_new_rows, reconcile_children_structural, reconcile_drive_change},
    local::rows::{filter_entries, row_to_entry},
    ports::{FolderCoverage, IndexPatch, IndexedEntry},
};

use crate::limits::DEFAULT_FOLDER_STATS_MAX_ROWS;
use crate::limits::DEFAULT_FOLDER_STATS_TIMEOUT_MS;
use crate::limits::LOCAL_FOLDER_FIRST_PAGE;
use crate::limits::LOCAL_FOLDER_NEXT_PAGE;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderPreviewItem {
    pub entry_id: String,
    pub category: EntryCategory,
    pub modified_at: Option<String>,
}

/// BRW-B19a/d: why a guarded `reconcile_folder` commit did or did not land, so
/// the caller can retry only a discard caused by a parent-less mutation or
/// another folder's structural reconcile commit (not a scope-epoch
/// supersession, which never reaches this type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReconcileCommit {
    Committed,
    /// A parent-less index write or another folder's structural reconcile
    /// commit bumped the reconcile fence during the crawl (BRW-B19d).
    MutationStale,
    /// The patch did not land on the active generation (activation race).
    NotApplied,
}

/// What a folder listing is committed against.
#[derive(Clone, Copy)]
pub(crate) struct ReconcileFence {
    /// The fence of the account before the listing began.
    pub before: u64,
    /// LIB-B68: no page asked for the listing. When it only adds rows that no
    /// folder holds yet it is not structural, so reading many folders in a row
    /// does not make an open page read its folder again.
    pub background: bool,
}

struct FolderChain {
    session: String,
    account: AccountScope,
    query: DriveListQuery,
    generation: Option<i64>,
    ids: Vec<String>,
}

#[derive(Default)]
pub(in crate::search) struct FolderSnapshots {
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
                let mut state = crate::shared::sync::lock(&self.state);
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
                .filter(|entry| !mypikpak_domain::drive::is_internal_staging_name(&entry.name))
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
            let mut state = crate::shared::sync::lock(&self.state);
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

    pub(crate) async fn reconcile_folder(
        &self,
        account: &AccountScope,
        parent_id: Option<&EntryId>,
        entries: &[DriveEntry],
        fence: ReconcileFence,
    ) -> Result<ReconcileCommit, DomainError> {
        let ReconcileFence {
            before: fence_before,
            background,
        } = fence;
        let indexed: Vec<_> = entries
            .iter()
            .map(|entry| IndexedEntry {
                width: entry.width,
                height: entry.height,
                entry_id: entry.id.0.clone(),
                parent_id: parent_id.map(|id| id.0.clone()),
                display_name: entry.name.clone(),
                folded_name: crate::search::fold_name(&entry.name),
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
        let parent = parent_id.map(|id| id.0.clone());
        let account = account.clone();
        let account_for_commit = account.clone();
        let parent_for_commit = parent.clone();
        let state = Arc::clone(&self.state);
        let gate = Arc::clone(&self.mutation_gate);
        let store = self.store_ref()?.clone();
        // BRW-B19d (PR-3): ONE stored-children read feeds both the structural
        // decision and the published `DriveChange` (no second query path); a
        // failed read is conservatively structural and publishes no change.
        let stored_children = store.children(&account, parent.as_deref());
        let structural = match &stored_children {
            Ok(rows) => {
                reconcile_children_structural(rows, &indexed)
                    && !(background && only_new_rows(store.as_ref(), &account, rows, &indexed))
            }
            Err(_) => true,
        };
        let now_ms = self.clock.now_ms();
        let drive_change = stored_children
            .as_ref()
            .ok()
            .and_then(|rows| reconcile_drive_change(&account, &parent, rows, &indexed, now_ms));
        let monotonic_ms = self.monotonic_ms();
        let patch = IndexPatch::ReconcileParent {
            parent_id: parent.clone(),
            entries: indexed,
        };
        let committed = crate::tasks::spawn_blocking(move || {
            let _gate = crate::shared::sync::lock(&gate);
            {
                let state = crate::shared::sync::lock(&state);
                // BA-10: activation is now async, so `activations_in_flight`
                // stays set briefly after the generation swap. The reconcile
                // fence alone supersedes a crawl overtaken by an activation
                // that began after it (that activation bumps the fence); the
                // patch is still logged to the building generation below, so
                // one that began before the crawl survives either ordering.
                // BRW-B19d: the check is the fence, not `mutation_epoch` —
                // another folder's non-structural commit leaves this crawl
                // alone.
                if state.reconcile_fence_of(&account_for_commit) != fence_before {
                    return Ok(ReconcileCommit::MutationStale);
                }
            }
            let has_active = store.status(&account_for_commit)?.active.is_some();
            {
                let mut state = crate::shared::sync::lock(&state);
                // BRW-B19d (PR-2/PR-5): `mutation_epoch` keeps invalidating
                // caches/stats (unchanged); the account cooldowns are no
                // longer cleared at this bump.
                state.mutation_epoch = state.mutation_epoch.wrapping_add(1);
                state.stats_cache.clear();
                if let Some(build) = state
                    .building
                    .as_ref()
                    .filter(|build| build.account == account_for_commit)
                {
                    crate::shared::sync::lock(&build.patch_log).push(patch.clone());
                }
                if !has_active {
                    let l2 = state
                        .l2_entries
                        .entry(account_for_commit.clone())
                        .or_default();
                    crate::search::incremental::changes_since::apply_l2_patches(
                        l2,
                        std::slice::from_ref(&patch),
                    );
                }
            }
            let outcome = store.apply_active_patches(
                &account_for_commit,
                std::slice::from_ref(&patch),
                None,
            )?;
            let committed = outcome.applied || !has_active;
            {
                let mut state = crate::shared::sync::lock(&state);
                state.mutation_epoch = state.mutation_epoch.wrapping_add(1);
                state.stats_cache.clear();
                // BRW-B19d (PR-5): only a committed structural change is a
                // parent-less event: bump the fence inside the gate after the
                // apply and clear the account's cooldowns. A non-structural
                // commit touches only X's own entry (before re-inserting it);
                // a not-landed commit touches none.
                if committed {
                    if structural {
                        state.bump_reconcile_fence(&account_for_commit);
                        state
                            .reconcile_cooldowns
                            .retain(|(scope, _), _| scope != &account_for_commit);
                    } else {
                        state
                            .reconcile_cooldowns
                            .remove(&(account_for_commit.clone(), parent_for_commit.clone()));
                    }
                }
            }
            store.mark_folder_coverage(
                &account_for_commit,
                parent_for_commit.as_deref(),
                true,
                Some(now_ms),
            )?;
            Ok::<ReconcileCommit, DomainError>(if committed {
                ReconcileCommit::Committed
            } else {
                ReconcileCommit::NotApplied
            })
        })
        .await
        .map_err(|_| DomainError::StorageFailed)??;
        if committed != ReconcileCommit::Committed {
            return Ok(committed);
        }
        if let Some(change) = drive_change {
            self.publish_drive_change(change);
        }
        self.invalidate_cache_bytes(&account);
        let mut state = crate::shared::sync::lock(&self.state);
        // BRW-B19d (PR-1): X records its own cooldown only when nothing that
        // fences crawls happened during it — the fence moved exactly by X's
        // own structural commit (or not at all) and no activation is in
        // flight. A concurrent non-structural commit elsewhere no longer
        // blocks the record (the live poison this task removes).
        let expected_fence = fence_before.wrapping_add(u64::from(structural));
        if state.reconcile_fence_of(&account) != expected_fence || state.activations_in_flight != 0
        {
            return Ok(ReconcileCommit::Committed);
        }
        if state.reconcile_cooldowns.len() >= 256 {
            state.reconcile_cooldowns.clear();
        }
        state
            .reconcile_cooldowns
            .insert((account, parent), monotonic_ms);
        Ok(ReconcileCommit::Committed)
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
            Some(self.clock.now_ms()),
        )
    }

    pub(crate) async fn cached_folder_stats(
        &self,
        account: &AccountScope,
        folder_id: &EntryId,
    ) -> Result<Option<FolderStats>, DomainError> {
        let epoch_before = crate::shared::sync::lock(&self.state).mutation_epoch;
        let Some(generation) = self.selected_index_generation(account) else {
            return self.local_folder_stats(account, folder_id).await;
        };
        let key = (account.clone(), generation, folder_id.0.clone());
        {
            let state = crate::shared::sync::lock(&self.state);
            if state.mutation_epoch == epoch_before
                && state.activations_in_flight == 0
                && let Some(stats) = state.stats_cache.get(&key)
            {
                return Ok(Some(stats.clone()));
            }
        }
        let result = self.local_folder_stats(account, folder_id).await?;
        if let Some(stats) = &result {
            let mut state = crate::shared::sync::lock(&self.state);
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
        crate::tasks::spawn_blocking(move || {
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
        use crate::limits::MAX_PREVIEW_TILES;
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

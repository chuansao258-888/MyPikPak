//! BRW-B08a: bounded in-memory ordered-id snapshots for Local Recent paging.
//!
//! Page 1 sorts the whole 30-day window once; continuation pages then read only
//! their own slice of entry ids. An evicted or stale chain falls back to the
//! full read, so the snapshot is a performance path, never a correctness one.

use std::collections::{HashMap, VecDeque};

use mypikpak_domain::{
    drive::{DriveEntry, DrivePage},
    error::DomainError,
    session::AccountScope,
};

use super::{
    SearchService,
    local::cursor::encode_local_recent_cursor,
    local::rows::row_to_entry,
    ports::{GenerationState, IndexedRow},
};

/// Chains kept at once; the oldest is dropped first.
const MAX_RECENT_CHAINS: usize = 8;
/// Longest window kept in memory; a longer one re-reads on every page.
const MAX_RECENT_CHAIN_IDS: usize = 20_000;

struct RecentChain {
    account: AccountScope,
    generation: i64,
    entry_ids: Vec<String>,
}

/// Opaque-chain-id keyed LRU of page-1 ordered entry ids.
#[derive(Default)]
pub(crate) struct RecentSnapshots {
    chains: HashMap<u64, RecentChain>,
    /// Least-recently-used first.
    order: VecDeque<u64>,
    next_id: u64,
}

impl RecentSnapshots {
    /// Records page 1's ordered ids and returns the chain id the continuation
    /// cursor carries, or `None` when there is nothing to snapshot (no selected
    /// generation, an empty window, or a window too large to keep).
    pub(crate) fn remember(
        &mut self,
        account: &AccountScope,
        generation: Option<i64>,
        entry_ids: Vec<String>,
    ) -> Option<u64> {
        let generation = generation?;
        if entry_ids.is_empty() || entry_ids.len() > MAX_RECENT_CHAIN_IDS {
            return None;
        }
        self.next_id += 1;
        let chain_id = self.next_id;
        self.chains.insert(
            chain_id,
            RecentChain {
                account: account.clone(),
                generation,
                entry_ids,
            },
        );
        self.order.push_back(chain_id);
        while self.chains.len() > MAX_RECENT_CHAINS {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.chains.remove(&oldest);
        }
        Some(chain_id)
    }

    /// The ordered ids of one continuation slice plus the chain's total length.
    /// `None` when the chain is gone or the account / selected generation moved
    /// on since page 1.
    pub(crate) fn page(
        &mut self,
        account: &AccountScope,
        generation: Option<i64>,
        chain_id: u64,
        offset: usize,
        limit: usize,
    ) -> Option<(Vec<String>, usize)> {
        let chain = self.chains.get(&chain_id)?;
        if &chain.account != account || Some(chain.generation) != generation {
            return None;
        }
        let total = chain.entry_ids.len();
        let start = offset.min(total);
        let end = start.saturating_add(limit).min(total);
        let ids = chain.entry_ids[start..end].to_vec();
        // Touch: a live chain survives longer than an idle one.
        if let Some(index) = self.order.iter().position(|&id| id == chain_id) {
            self.order.remove(index);
            self.order.push_back(chain_id);
        }
        Some((ids, total))
    }
}

impl SearchService {
    /// The generation a facet read resolves to: the active one, else the newest
    /// building one (mirrors the store's `selected_generation`).
    pub(crate) fn selected_index_generation(&self, account: &AccountScope) -> Option<i64> {
        let record = self.store_ref().ok()?.status(account).ok()?;
        record
            .active
            .as_ref()
            .map(|active| active.generation)
            .or_else(|| {
                record
                    .latest
                    .as_ref()
                    .filter(|latest| latest.state == GenerationState::Building)
                    .map(|latest| latest.generation)
            })
    }

    pub(crate) fn remember_recent_chain(
        &self,
        account: &AccountScope,
        entry_ids: Vec<String>,
    ) -> Option<u64> {
        let generation = self.selected_index_generation(account);
        let mut state = crate::shared::sync::lock(&self.state);
        state.recent_chains.remember(account, generation, entry_ids)
    }

    /// BRW-B08a: a continuation page whose chain is still valid loads exactly
    /// its own ids by `entry_id`. Rows deleted since page 1 are skipped.
    pub(crate) fn recent_chain_page(
        &self,
        account: &AccountScope,
        chain_id: u64,
        cutoff_ms: i64,
        offset: usize,
        limit: usize,
    ) -> Result<Option<DrivePage>, DomainError> {
        let generation = self.selected_index_generation(account);
        let slice = {
            let mut state = crate::shared::sync::lock(&self.state);
            state
                .recent_chains
                .page(account, generation, chain_id, offset, limit)
        };
        let Some((ids, total)) = slice else {
            return Ok(None);
        };
        let mut by_id: HashMap<String, IndexedRow> = self
            .store_ref()?
            .entries_by_ids(account, &ids)?
            .into_iter()
            .map(|row| (row.entry_id.clone(), row))
            .collect();
        let items: Vec<DriveEntry> = ids
            .iter()
            .filter_map(|entry_id| by_id.remove(entry_id))
            .map(row_to_entry)
            .collect();
        let end = offset.saturating_add(ids.len());
        Ok(Some(DrivePage {
            items,
            next_cursor: (end < total)
                .then(|| encode_local_recent_cursor(cutoff_ms, end, Some(chain_id))),
        }))
    }
}

use std::collections::{HashSet, VecDeque};

use crate::shared::cursor_chain::MAX_CHAINS;
use mypikpak_domain::{
    drive::{DriveEntry, DriveListQuery, DrivePage, EntryId, FilterCategory},
    session::AccountScope,
};

#[derive(Clone, PartialEq, Eq)]
struct ChainKey {
    account: AccountScope,
    query: DriveListQuery,
}

struct ChainState {
    key: ChainKey,
    seen_cursors: HashSet<Option<String>>,
    entries: Vec<DriveEntry>,
    poisoned: bool,
}

/// Tracks up to 16 active `(account, parent, query)` directory browse chains
/// so L2 can reconcile a directory's indexed children when a full unfiltered
/// listing finishes without duplicate cursors (M7-R3).
#[derive(Default)]
pub struct BrowseTracker {
    chains: VecDeque<ChainState>,
}

impl BrowseTracker {
    pub fn record_page(
        &mut self,
        account: &AccountScope,
        query: &DriveListQuery,
        page: &DrivePage,
    ) -> Option<(Option<EntryId>, Vec<DriveEntry>)> {
        if query.filter_category != FilterCategory::All {
            return None;
        }
        let mut normalized_query = query.clone();
        normalized_query.cursor = None;
        let key = ChainKey {
            account: account.clone(),
            query: normalized_query,
        };

        if query.cursor.is_none() {
            self.chains.retain(|chain| chain.key != key);
            if self.chains.len() >= MAX_CHAINS {
                self.chains.pop_front();
            }
            self.chains.push_back(ChainState {
                key: key.clone(),
                seen_cursors: HashSet::new(),
                entries: Vec::new(),
                poisoned: false,
            });
        }

        let index = self.chains.iter().position(|chain| chain.key == key)?;
        let chain = &mut self.chains[index];
        if !chain.seen_cursors.insert(query.cursor.clone()) {
            chain.poisoned = true;
            return None;
        }
        if let Some(next) = &page.next_cursor
            && chain.seen_cursors.contains(&Some(next.clone()))
        {
            chain.poisoned = true;
            return None;
        }
        chain.entries.extend(page.items.iter().cloned());

        if page.next_cursor.is_none() {
            let finished = self.chains.remove(index)?;
            if finished.poisoned {
                return None;
            }
            return Some((query.parent_id.clone(), finished.entries));
        }
        None
    }
}

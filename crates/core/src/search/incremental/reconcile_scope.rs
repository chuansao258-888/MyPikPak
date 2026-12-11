use std::collections::{HashMap, VecDeque};

/// Per-scope page-1 epochs used to supersede in-flight directory reconciles.
/// A scope is (account, parent_id), so a reconcile for one folder is only
/// cancelled by a newer page-1 read of the same folder — never by reads of
/// other folders, facets or the folder picker. Bounded FIFO: the oldest
/// scopes are dropped first; an evicted entry simply reads as superseded,
/// which the caller handles as a silent cancellation.
pub struct ScopeEpochs {
    epochs: HashMap<(String, Option<String>), u64>,
    order: VecDeque<(String, Option<String>)>,
    capacity: usize,
}

const SCOPE_CAPACITY: usize = 256;

impl ScopeEpochs {
    pub fn new() -> Self {
        Self {
            epochs: HashMap::new(),
            order: VecDeque::new(),
            capacity: SCOPE_CAPACITY,
        }
    }

    pub fn bump(&mut self, account: &str, parent_id: Option<&str>) -> u64 {
        let key = (account.to_owned(), parent_id.map(str::to_owned));
        let epoch = self.epochs.get(&key).copied().unwrap_or(0) + 1;
        self.epochs.insert(key.clone(), epoch);
        self.order.push_back(key);
        while self.epochs.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.epochs.remove(&oldest);
            }
        }
        epoch
    }

    /// UPL-PR-5: read the current epoch without bumping it, so an observer
    /// reconcile runs at the user's scope and is itself superseded by the
    /// user's next folder open.
    pub fn current(&self, account: &str, parent_id: Option<&str>) -> Option<u64> {
        self.epochs
            .get(&(account.to_owned(), parent_id.map(str::to_owned)))
            .copied()
    }

    pub fn is_current(&self, account: &str, parent_id: Option<&str>, epoch: u64) -> bool {
        self.epochs
            .get(&(account.to_owned(), parent_id.map(str::to_owned)))
            .is_some_and(|current| *current == epoch)
    }
}

impl Default for ScopeEpochs {
    fn default() -> Self {
        Self::new()
    }
}

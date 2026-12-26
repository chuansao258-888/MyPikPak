use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, Weak};

use mypikpak_domain::session::AccountScope;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

type ScopeKey = (AccountScope, Option<String>);

/// One `(account, parent)` slot: the current page-1 epoch (persisted for as long
/// as the slot lives, so a supersession check outlives the transient gate) and a
/// `Weak` handle to the async gate. The gate `Arc` only exists while a critical
/// sequence holds it, so an idle slot costs its epoch alone.
struct ScopeState {
    epoch: Arc<AtomicU64>,
    gate: Weak<Semaphore>,
    /// LIB-B68: a page opened the folder; a background read leaves no mark.
    opened: bool,
}

impl ScopeState {
    fn in_use(&self) -> bool {
        self.gate.strong_count() > 0 || Arc::strong_count(&self.epoch) > 1
    }
}

/// AUD-R05: per-scope page-1 epochs and per-scope async gates used to supersede
/// and serialize in-flight directory reconciles. A scope is `(account,
/// parent_id)`, so a reconcile for one folder is only cancelled by — or made to
/// wait on — a newer page-1 read of the *same* folder; reads and commits of
/// other folders, facets and the folder picker use different gates and never
/// wait behind this folder's storage I/O. Epoch values come from a single
/// process-wide monotonic counter, so a slot that is evicted and later reopened
/// can never reissue an epoch a still-running crawl might mistake for its own.
/// Bounded FIFO: the oldest *idle* slots are dropped first, those that no page
/// opened before all others; an evicted slot simply reads as superseded, which
/// the caller handles as a silent cancellation. Slots whose gate is currently
/// held are never evicted, so an active gate never splits into two.
pub struct ScopeEpochs {
    registry: StdMutex<Registry>,
    next_epoch: AtomicU64,
}

struct Registry {
    scopes: HashMap<ScopeKey, ScopeState>,
    order: VecDeque<ScopeKey>,
    capacity: usize,
}

impl Registry {
    /// Mark `key` as most-recently used and drop the oldest idle slots past the
    /// capacity. A slot with a live gate is skipped, keeping the 256 bound for
    /// idle scopes without ever evicting a scope in the middle of a sequence.
    fn touch(&mut self, key: &ScopeKey) {
        self.order.retain(|existing| existing != key);
        self.order.push_back(key.clone());
        while self.scopes.len() > self.capacity {
            let Some(victim) = self
                .oldest_idle(false)
                .or_else(|| self.oldest_idle(true))
                .and_then(|at| self.order.remove(at))
            else {
                break;
            };
            self.scopes.remove(&victim);
        }
    }

    fn oldest_idle(&self, opened: bool) -> Option<usize> {
        self.order.iter().position(|key| {
            self.scopes
                .get(key)
                .is_some_and(|state| state.opened == opened && !state.in_use())
        })
    }
}

/// An owned per-scope gate: holds the gate permit (and, through it, a live
/// `Arc<Semaphore>`) for the whole critical sequence, so a same-folder reopen
/// `bump` either lands before this guard is taken or waits behind it — never
/// races its write. The gate stays registered (never evicted, never split) while
/// a guard is alive.
pub struct ScopeGuard {
    key: ScopeKey,
    epoch: Arc<AtomicU64>,
    _permit: Option<OwnedSemaphorePermit>,
}

use crate::limits::SCOPE_CAPACITY;

impl ScopeEpochs {
    pub fn new() -> Self {
        Self {
            registry: StdMutex::new(Registry {
                scopes: HashMap::new(),
                order: VecDeque::new(),
                capacity: SCOPE_CAPACITY,
            }),
            next_epoch: AtomicU64::new(0),
        }
    }

    fn key(account: &str, parent_id: Option<&str>) -> ScopeKey {
        (account.to_owned(), parent_id.map(str::to_owned))
    }

    /// Take the per-scope gate for a critical sequence: a short table lock fetches
    /// (or creates) the slot and its gate, then the gate is awaited with the table
    /// released, so no storage is ever waited on under a registry lock.
    pub(crate) async fn acquire(&self, account: &str, parent_id: Option<&str>) -> ScopeGuard {
        let key = Self::key(account, parent_id);
        let (epoch, gate) = {
            let mut registry = crate::shared::sync::lock(&self.registry);
            let state = registry
                .scopes
                .entry(key.clone())
                .or_insert_with(|| ScopeState {
                    epoch: Arc::new(AtomicU64::new(0)),
                    gate: Weak::new(),
                    opened: false,
                });
            // Reuse the live gate whenever one exists, so concurrent same-folder
            // sequences share it; only an idle/evicted slot mints a fresh gate.
            let gate = state.gate.upgrade().unwrap_or_else(|| {
                let fresh = Arc::new(Semaphore::new(crate::limits::SCOPE_GATE_PERMITS));
                state.gate = Arc::downgrade(&fresh);
                fresh
            });
            let epoch = Arc::clone(&state.epoch);
            registry.touch(&key);
            (epoch, gate)
        };
        let permit = Arc::clone(&gate).acquire_owned().await.ok();
        ScopeGuard {
            key,
            epoch,
            _permit: permit,
        }
    }

    /// True while `epoch` is still this scope's current epoch and the slot it was
    /// issued from is still registered (identity check: an evicted-then-reopened
    /// slot has a different epoch cell, so a stale crawl is superseded, never
    /// matched by coincidence).
    pub(crate) fn guard_is_current(&self, guard: &ScopeGuard, epoch: u64) -> bool {
        let registry = crate::shared::sync::lock(&self.registry);
        registry.scopes.get(&guard.key).is_some_and(|state| {
            Arc::ptr_eq(&state.epoch, &guard.epoch) && state.epoch.load(Ordering::Acquire) == epoch
        })
    }

    /// Bump the epoch for a page-1 read under the same per-scope gate that a
    /// commit holds, so a reopen of a folder serializes against that folder's
    /// in-flight commit and supersedes any crawl still running for it. Other
    /// folders use a different gate, so an unrelated page-1 read never waits
    /// behind this folder's commit.
    pub async fn bump(&self, account: &str, parent_id: Option<&str>) -> u64 {
        let guard = self.acquire(account, parent_id).await;
        let epoch = self.next_epoch.fetch_add(1, Ordering::Relaxed) + 1;
        guard.epoch.store(epoch, Ordering::Release);
        let mut registry = crate::shared::sync::lock(&self.registry);
        if let Some(state) = registry.scopes.get_mut(&guard.key) {
            state.opened = true;
        }
        epoch
    }

    /// LIB-B68: the current epoch of a folder that a page opened.
    pub(crate) fn opened(&self, account: &str, parent_id: Option<&str>) -> Option<u64> {
        let registry = crate::shared::sync::lock(&self.registry);
        registry
            .scopes
            .get(&Self::key(account, parent_id))
            .filter(|state| state.opened)
            .map(|state| state.epoch.load(Ordering::Acquire))
    }

    /// LIB-B68: keeps the slot of a background crawl while the value lives; it
    /// would else be the first to go when open pages fill the registry.
    pub(crate) fn pin(&self, account: &str, parent_id: Option<&str>) -> Option<Arc<AtomicU64>> {
        let registry = crate::shared::sync::lock(&self.registry);
        registry
            .scopes
            .get(&Self::key(account, parent_id))
            .map(|state| Arc::clone(&state.epoch))
    }

    /// LIB-B68: every scope opened after this call has a higher epoch.
    pub(crate) fn latest(&self) -> u64 {
        self.next_epoch.load(Ordering::Acquire)
    }

    /// UPL-PR-5: read the current epoch without bumping it, so an observer
    /// reconcile runs at the user's scope and is itself superseded by the
    /// user's next folder open.
    pub fn current(&self, account: &str, parent_id: Option<&str>) -> Option<u64> {
        let registry = crate::shared::sync::lock(&self.registry);
        registry
            .scopes
            .get(&Self::key(account, parent_id))
            .map(|state| state.epoch.load(Ordering::Acquire))
            .filter(|epoch| *epoch != 0)
    }

    /// UPL-PR-5 / LC-5: read the current epoch or allocate the first one
    /// atomically under the per-scope gate, so an observer never supersedes
    /// a concurrent first folder open.
    pub async fn current_or_initialize(&self, account: &str, parent_id: Option<&str>) -> u64 {
        let guard = self.acquire(account, parent_id).await;
        let current = guard.epoch.load(Ordering::Acquire);
        if current != 0 {
            return current;
        }
        let epoch = self.next_epoch.fetch_add(1, Ordering::Relaxed) + 1;
        guard.epoch.store(epoch, Ordering::Release);
        epoch
    }

    pub fn is_current(&self, account: &str, parent_id: Option<&str>, epoch: u64) -> bool {
        let registry = crate::shared::sync::lock(&self.registry);
        registry
            .scopes
            .get(&Self::key(account, parent_id))
            .is_some_and(|state| state.epoch.load(Ordering::Acquire) == epoch)
    }
}

impl Default for ScopeEpochs {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::ScopeEpochs;
    use std::sync::Arc;

    #[tokio::test]
    async fn current_or_initialize_does_not_supersede_concurrent_first_bump() {
        let epochs = Arc::new(ScopeEpochs::new());
        let hold = epochs.acquire("acc", Some("f1")).await;

        let user = {
            let epochs = Arc::clone(&epochs);
            tokio::spawn(async move { epochs.bump("acc", Some("f1")).await })
        };
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        let observer = {
            let epochs = Arc::clone(&epochs);
            tokio::spawn(async move { epochs.current_or_initialize("acc", Some("f1")).await })
        };
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        drop(hold);

        let user_epoch = user.await.unwrap();
        let observer_epoch = observer.await.unwrap();
        assert_eq!(user_epoch, 1);
        assert_eq!(observer_epoch, 1);
        assert!(epochs.is_current("acc", Some("f1"), user_epoch));

        // Unopened scope initializes cleanly once.
        let fresh = epochs.current_or_initialize("acc", Some("f2")).await;
        assert_eq!(fresh, 2);
        assert_eq!(epochs.current_or_initialize("acc", Some("f2")).await, 2);
    }

    #[tokio::test]
    async fn lib_b68_background_scopes_go_first_and_never_while_they_are_read() {
        let epochs = ScopeEpochs::new();
        epochs.registry.lock().unwrap().capacity = 3;
        let page = epochs.bump("acc", Some("page")).await;
        let read = epochs.current_or_initialize("acc", Some("read")).await;
        let slot = epochs.pin("acc", Some("read"));
        for folder in ["b1", "b2", "b3", "b4"] {
            epochs.current_or_initialize("acc", Some(folder)).await;
        }
        assert_eq!(epochs.opened("acc", Some("page")), Some(page));
        assert!(epochs.is_current("acc", Some("read"), read));
        assert_eq!(epochs.opened("acc", Some("read")), None);
        assert_eq!(epochs.current("acc", Some("b3")), None);

        drop(slot);
        epochs.current_or_initialize("acc", Some("b5")).await;
        assert_eq!(epochs.current("acc", Some("read")), None);
        assert_eq!(epochs.opened("acc", Some("page")), Some(page));
    }
}

use super::LibraryStore;
use crate::search::IndexChangeObserver;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Condvar, Mutex},
    thread,
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum PendingSync {
    Full,
    Parents(HashSet<String>),
}

impl PendingSync {
    fn merge(&mut self, incoming: Self) {
        match (self, incoming) {
            (Self::Full, _) => {}
            (pending, Self::Full) => *pending = Self::Full,
            (Self::Parents(current), Self::Parents(next)) => current.extend(next),
        }
    }
}

#[derive(Default)]
struct QueueState {
    pending: HashMap<String, PendingSync>,
}

pub struct LibrarySyncQueue {
    state: Arc<(Mutex<QueueState>, Condvar)>,
}

impl LibrarySyncQueue {
    pub fn new(store: Arc<dyn LibraryStore>) -> Arc<Self> {
        let state = Arc::new((Mutex::new(QueueState::default()), Condvar::new()));
        let worker_state = state.clone();
        thread::Builder::new()
            .name("library-index-sync".into())
            .spawn(move || {
                loop {
                    let batch = {
                        let (lock, wake) = &*worker_state;
                        let mut queue = lock.lock().expect("library sync queue lock");
                        while queue.pending.is_empty() {
                            queue = wake.wait(queue).expect("library sync queue wait");
                        }
                        std::mem::take(&mut queue.pending)
                    };
                    for (account, sync) in batch {
                        match sync {
                            PendingSync::Full => {
                                let _ = store.sync_now(&account);
                            }
                            PendingSync::Parents(parents) => {
                                let parents = parents.into_iter().collect::<Vec<_>>();
                                let _ = store.sync_parents(&account, &parents);
                            }
                        }
                    }
                }
            })
            .expect("library sync worker thread");
        Arc::new(Self { state })
    }

    pub fn enqueue_full(&self, account: &str) {
        self.enqueue(account, PendingSync::Full);
    }

    pub fn enqueue_parents(&self, account: &str, parent_ids: &[String]) {
        if parent_ids.is_empty() {
            return;
        }
        self.enqueue(
            account,
            PendingSync::Parents(parent_ids.iter().cloned().collect()),
        );
    }

    fn enqueue(&self, account: &str, incoming: PendingSync) {
        let (lock, wake) = &*self.state;
        let mut queue = lock.lock().expect("library sync queue lock");
        queue
            .pending
            .entry(account.to_owned())
            .and_modify(|pending| pending.merge(incoming.clone()))
            .or_insert(incoming);
        wake.notify_one();
    }
}

impl IndexChangeObserver for LibrarySyncQueue {
    fn generation_activated(&self, account: &str) {
        self.enqueue_full(account);
    }
    fn patches_applied(&self, account: &str, parent_ids: &[String]) {
        self.enqueue_parents(account, parent_ids);
    }
}

#[cfg(test)]
mod tests {
    use super::{PendingSync, QueueState};
    use std::collections::HashSet;

    #[test]
    fn lib_b02_observer_coalesces_bursts() {
        let mut queue = QueueState::default();
        queue.pending.insert(
            "a".into(),
            PendingSync::Parents(HashSet::from(["p1".into()])),
        );
        queue
            .pending
            .get_mut("a")
            .unwrap()
            .merge(PendingSync::Parents(HashSet::from(["p2".into()])));
        assert_eq!(
            queue.pending["a"],
            PendingSync::Parents(HashSet::from(["p1".into(), "p2".into()]))
        );
        queue.pending.get_mut("a").unwrap().merge(PendingSync::Full);
        queue
            .pending
            .get_mut("a")
            .unwrap()
            .merge(PendingSync::Parents(HashSet::from(["p3".into()])));
        assert_eq!(queue.pending["a"], PendingSync::Full);
    }
}

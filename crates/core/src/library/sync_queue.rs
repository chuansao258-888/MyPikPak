use super::{LibraryStore, SyncStats};
use crate::search::IndexChangeObserver;
use mypikpak_domain::error::DomainError;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex},
    thread,
};

pub trait SyncNotifier: Send + Sync {
    fn finished(
        &self,
        account: &str,
        requested: &BTreeSet<String>,
        outcome: &Result<SyncStats, DomainError>,
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PendingSync {
    Full {
        requested: BTreeSet<String>,
    },
    Parents {
        parents: HashSet<String>,
        requested: BTreeSet<String>,
    },
}

impl PendingSync {
    fn merge(&mut self, incoming: Self) {
        let requested = match self {
            Self::Full { requested } | Self::Parents { requested, .. } => requested,
        };
        let incoming_requested = match &incoming {
            Self::Full { requested } | Self::Parents { requested, .. } => requested,
        };
        requested.extend(incoming_requested.iter().cloned());
        match (self, incoming) {
            (Self::Full { .. }, _) => {}
            (pending @ Self::Parents { .. }, Self::Full { .. }) => {
                let requested = match pending {
                    Self::Parents { requested, .. } => requested.clone(),
                    Self::Full { .. } => unreachable!(),
                };
                *pending = Self::Full { requested };
            }
            (Self::Parents { parents, .. }, Self::Parents { parents: next, .. }) => {
                parents.extend(next);
            }
        }
    }
}

#[derive(Default)]
struct QueueState {
    pending: HashMap<String, PendingSync>,
}

fn recover_store_call(
    call: impl FnOnce() -> Result<SyncStats, DomainError>,
) -> Result<SyncStats, DomainError> {
    catch_unwind(AssertUnwindSafe(call)).unwrap_or(Err(DomainError::StorageFailed))
}

fn notify_finished(
    notifier: &dyn SyncNotifier,
    account: &str,
    requested: &BTreeSet<String>,
    outcome: &Result<SyncStats, DomainError>,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        notifier.finished(account, requested, outcome)
    }));
}

fn merge_pending(queue: &mut QueueState, account: &str, incoming: PendingSync) {
    queue
        .pending
        .entry(account.to_owned())
        .and_modify(|pending| pending.merge(incoming.clone()))
        .or_insert(incoming);
}

pub struct LibrarySyncQueue {
    state: Arc<(Mutex<QueueState>, Condvar)>,
}

impl LibrarySyncQueue {
    pub fn new(store: Arc<dyn LibraryStore>, notifier: Arc<dyn SyncNotifier>) -> Arc<Self> {
        let state = Arc::new((Mutex::new(QueueState::default()), Condvar::new()));
        let worker_state = state.clone();
        thread::Builder::new()
            .name("library-index-sync".into())
            .spawn(move || {
                loop {
                    let batch = {
                        let (lock, wake) = &*worker_state;
                        let mut queue = lock.lock().unwrap_or_else(|poison| poison.into_inner());
                        while queue.pending.is_empty() {
                            queue = wake
                                .wait(queue)
                                .unwrap_or_else(|poison| poison.into_inner());
                        }
                        std::mem::take(&mut queue.pending)
                    };
                    for (account, sync) in batch {
                        let (requested, outcome) = match sync {
                            PendingSync::Full { requested } => {
                                let outcome = recover_store_call(|| store.sync_now(&account));
                                (requested, outcome)
                            }
                            PendingSync::Parents { parents, requested } => {
                                let parents = parents.into_iter().collect::<Vec<_>>();
                                let outcome =
                                    recover_store_call(|| store.sync_parents(&account, &parents));
                                (requested, outcome)
                            }
                        };
                        notify_finished(notifier.as_ref(), &account, &requested, &outcome);
                    }
                }
            })
            .expect("library sync worker thread");
        Arc::new(Self { state })
    }

    pub fn enqueue_full(&self, account: &str, requested: &BTreeSet<String>) {
        self.enqueue(
            account,
            PendingSync::Full {
                requested: requested.clone(),
            },
        );
    }

    pub fn enqueue_parents(&self, account: &str, parent_ids: &[String]) {
        if parent_ids.is_empty() {
            return;
        }
        self.enqueue(
            account,
            PendingSync::Parents {
                parents: parent_ids.iter().cloned().collect(),
                requested: BTreeSet::new(),
            },
        );
    }

    fn enqueue(&self, account: &str, incoming: PendingSync) {
        let (lock, wake) = &*self.state;
        let mut queue = lock.lock().unwrap_or_else(|poison| poison.into_inner());
        merge_pending(&mut queue, account, incoming);
        wake.notify_one();
    }
}

impl IndexChangeObserver for LibrarySyncQueue {
    fn generation_activated(&self, account: &str) {
        self.enqueue_full(account, &BTreeSet::new());
    }
    fn patches_applied(&self, account: &str, parent_ids: &[String]) {
        self.enqueue_parents(account, parent_ids);
    }
}

#[cfg(test)]
mod tests {
    use super::SyncStats;
    use super::{
        PendingSync, QueueState, SyncNotifier, merge_pending, notify_finished, recover_store_call,
    };
    use mypikpak_domain::error::DomainError;
    use std::collections::{BTreeSet, HashSet};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct NotifyCounter(AtomicUsize);
    impl SyncNotifier for NotifyCounter {
        fn finished(&self, _: &str, _: &BTreeSet<String>, _: &Result<SyncStats, DomainError>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn lib_b02_observer_coalesces_bursts() {
        let mut queue = QueueState::default();
        queue.pending.insert(
            "a".into(),
            PendingSync::Parents {
                parents: HashSet::from(["p1".into()]),
                requested: BTreeSet::new(),
            },
        );
        queue
            .pending
            .get_mut("a")
            .unwrap()
            .merge(PendingSync::Parents {
                parents: HashSet::from(["p2".into()]),
                requested: BTreeSet::new(),
            });
        assert_eq!(
            queue.pending["a"],
            PendingSync::Parents {
                parents: HashSet::from(["p1".into(), "p2".into()]),
                requested: BTreeSet::new(),
            }
        );
        queue
            .pending
            .get_mut("a")
            .unwrap()
            .merge(PendingSync::Full {
                requested: BTreeSet::from(["s1".into()]),
            });
        queue
            .pending
            .get_mut("a")
            .unwrap()
            .merge(PendingSync::Parents {
                parents: HashSet::from(["p3".into()]),
                requested: BTreeSet::from(["s2".into()]),
            });
        assert_eq!(
            queue.pending["a"],
            PendingSync::Full {
                requested: BTreeSet::from(["s1".into(), "s2".into()]),
            }
        );
    }

    #[test]
    fn lib_b25_queue_coalesces_and_notifies_once() {
        let mut queue = QueueState::default();
        merge_pending(
            &mut queue,
            "a",
            PendingSync::Full {
                requested: BTreeSet::from(["s1".into()]),
            },
        );
        merge_pending(
            &mut queue,
            "a",
            PendingSync::Full {
                requested: BTreeSet::from(["s1".into()]),
            },
        );
        assert_eq!(queue.pending.len(), 1);
        assert_eq!(
            queue.pending["a"],
            PendingSync::Full {
                requested: BTreeSet::from(["s1".into()])
            }
        );
        let notifier = NotifyCounter(AtomicUsize::new(0));
        let PendingSync::Full { requested } = queue.pending.remove("a").unwrap() else {
            unreachable!()
        };
        notify_finished(&notifier, "a", &requested, &Ok(SyncStats::default()));
        assert_eq!(notifier.0.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn lib_b25_coalesced_sessions_all_notified() {
        let mut queue = QueueState::default();
        merge_pending(
            &mut queue,
            "a",
            PendingSync::Full {
                requested: BTreeSet::from(["s1".into()]),
            },
        );
        merge_pending(
            &mut queue,
            "a",
            PendingSync::Full {
                requested: BTreeSet::from(["s2".into()]),
            },
        );
        assert_eq!(
            queue.pending["a"],
            PendingSync::Full {
                requested: BTreeSet::from(["s1".into(), "s2".into()])
            }
        );
        let notifier = NotifyCounter(AtomicUsize::new(0));
        let PendingSync::Full { requested } = queue.pending.remove("a").unwrap() else {
            unreachable!()
        };
        assert_eq!(requested, BTreeSet::from(["s1".into(), "s2".into()]));
        notify_finished(&notifier, "a", &requested, &Ok(SyncStats::default()));
        assert_eq!(notifier.0.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn lib_b25_worker_survives_store_panic() {
        assert_eq!(
            recover_store_call(|| panic!("test store panic")),
            Err(DomainError::StorageFailed)
        );
        assert_eq!(
            recover_store_call(|| Ok(SyncStats {
                discovered: 1,
                ..Default::default()
            }))
            .unwrap()
            .discovered,
            1
        );
    }
}

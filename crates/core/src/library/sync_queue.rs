use super::{LibraryStore, SyncStats};
use crate::search::IndexChangeObserver;
use mypikpak_domain::error::DomainError;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// L10: a patch burst is coalesced for this long before one parents sync runs.
const PARENTS_DEBOUNCE: Duration = Duration::from_millis(crate::limits::PARENTS_SYNC_DEBOUNCE_MS);

pub trait SyncNotifier: Send + Sync {
    fn finished(
        &self,
        account: &str,
        requested: &BTreeSet<String>,
        outcome: &Result<SyncStats, DomainError>,
    );

    /// LIB-B73: the names of the stored tags could not be merged; the next sync tries again.
    fn tags_not_merged(&self) {}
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
        let current = std::mem::replace(
            self,
            Self::Parents {
                parents: HashSet::new(),
                requested: BTreeSet::new(),
            },
        );
        *self = match (current, incoming) {
            (Self::Full { mut requested }, Self::Full { requested: next })
            | (
                Self::Full { mut requested },
                Self::Parents {
                    requested: next, ..
                },
            ) => {
                requested.extend(next);
                Self::Full { requested }
            }
            (Self::Parents { mut requested, .. }, Self::Full { requested: next }) => {
                requested.extend(next);
                Self::Full { requested }
            }
            (
                Self::Parents {
                    mut parents,
                    mut requested,
                },
                Self::Parents {
                    parents: next,
                    requested: next_requested,
                },
            ) => {
                parents.extend(next);
                requested.extend(next_requested);
                Self::Parents { parents, requested }
            }
        };
    }
}

#[derive(Default)]
struct QueueState {
    pending: HashMap<String, PendingSync>,
    /// Earliest instant a pending parents batch may run (L10 debounce).
    parents_due: Option<tokio::time::Instant>,
    running: bool,
}

impl QueueState {
    fn has_full(&self) -> bool {
        self.pending
            .values()
            .any(|pending| matches!(pending, PendingSync::Full { .. }))
    }

    /// How long the worker still has to wait before running parents-only work.
    fn debounce_remaining(&self, now: tokio::time::Instant) -> Option<Duration> {
        if self.pending.is_empty() || self.has_full() {
            return None;
        }
        self.parents_due
            .map(|due| due.saturating_duration_since(now))
            .filter(|remaining| !remaining.is_zero())
    }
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
    merge_pending_at(
        queue,
        account,
        incoming,
        crate::shared::clock::monotonic_now(),
    );
}

fn merge_pending_at(
    queue: &mut QueueState,
    account: &str,
    incoming: PendingSync,
    now: tokio::time::Instant,
) {
    let parents_only = matches!(incoming, PendingSync::Parents { .. });
    queue
        .pending
        .entry(account.to_owned())
        .and_modify(|pending| pending.merge(incoming.clone()))
        .or_insert(incoming);
    if parents_only && !queue.has_full() {
        queue.parents_due = Some(now + PARENTS_DEBOUNCE);
    } else if queue.has_full() {
        queue.parents_due = None;
    }
}

pub struct LibrarySyncQueue {
    state: Arc<(Mutex<QueueState>, Condvar)>,
    /// Keeps the registered OS worker handle owned for the queue's lifetime.
    #[allow(dead_code)]
    tasks: crate::shared::tasks::TaskRegistry,
}

impl LibrarySyncQueue {
    pub fn new(
        store: Arc<dyn LibraryStore>,
        notifier: Arc<dyn SyncNotifier>,
    ) -> std::io::Result<Arc<Self>> {
        Self::with_tasks(
            store,
            notifier,
            crate::shared::tasks::TaskRegistry::default(),
        )
    }

    /// Builds the queue with a shared host-wide task registry so its index
    /// worker thread is stopped by exit teardown.
    // reuse-ignore: library index queue constructor (store + notifier + registry); the flagged mpv event thread is an unrelated FFI owner (token overlap only)
    pub fn with_tasks(
        store: Arc<dyn LibraryStore>,
        notifier: Arc<dyn SyncNotifier>,
        tasks: crate::shared::tasks::TaskRegistry,
    ) -> std::io::Result<Arc<Self>> {
        let state = Arc::new((Mutex::new(QueueState::default()), Condvar::new()));
        let worker_state = state.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let signal_stop = Arc::clone(&stop);
        let worker_stop = Arc::clone(&stop);
        let stop_state = state.clone();
        tasks.spawn_os_thread_with_stop(
            "library-index-sync",
            crate::shared::tasks::TaskScope::Global,
            move || {
                signal_stop.store(true, Ordering::SeqCst);
                let (lock, wake) = &*stop_state;
                let _guard = crate::shared::sync::lock(lock);
                wake.notify_all();
            },
            move || {
                // LIB-B73: once for each account after the start.
                let mut unified_accounts = HashSet::<String>::new();
                loop {
                    let batch = {
                        let (lock, wake) = &*worker_state;
                        let mut queue = crate::shared::sync::lock(lock);
                        loop {
                            if worker_stop.load(Ordering::SeqCst) {
                                return;
                            }
                            if queue.pending.is_empty() {
                                queue = wake
                                    .wait(queue)
                                    .unwrap_or_else(|poison| poison.into_inner());
                                continue;
                            }
                            let Some(remaining) =
                                queue.debounce_remaining(crate::shared::clock::monotonic_now())
                            else {
                                break;
                            };
                            let (next, _) = wake
                                .wait_timeout(queue, remaining)
                                .unwrap_or_else(|poison| poison.into_inner());
                            queue = next;
                        }
                        queue.parents_due = None;
                        queue.running = true;
                        std::mem::take(&mut queue.pending)
                    };
                    for (account, sync) in batch {
                        let unified = if unified_accounts.contains(&account) {
                            Ok(SyncStats::default())
                        } else {
                            recover_store_call(|| {
                                store
                                    .merge_tag_names(&account)
                                    .map(|rows_written| SyncStats {
                                        rows_written,
                                        ..Default::default()
                                    })
                            })
                            .inspect(|_| {
                                unified_accounts.insert(account.clone());
                            })
                            .inspect_err(|_| notifier.tags_not_merged())
                        };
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
                        // The changed tags count as written rows, so that the pages read again.
                        // A failed merge is no failed sync: the next sync tries it again.
                        let outcome = outcome.map(|mut stats| {
                            stats.rows_written += unified.map_or(0, |merged| merged.rows_written);
                            stats
                        });
                        notify_finished(notifier.as_ref(), &account, &requested, &outcome);
                    }
                    let (lock, _) = &*worker_state;
                    let mut queue = crate::shared::sync::lock(lock);
                    queue.running = false;
                }
            },
        )?;
        Ok(Arc::new(Self { state, tasks }))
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

    /// B13: true while a sync batch is running or queued.
    pub fn is_busy(&self) -> bool {
        let (lock, _) = &*self.state;
        let queue = crate::shared::sync::lock(lock);
        queue.running || !queue.pending.is_empty()
    }

    fn enqueue(&self, account: &str, incoming: PendingSync) {
        let (lock, wake) = &*self.state;
        let mut queue = crate::shared::sync::lock(lock);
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
        PARENTS_DEBOUNCE, PendingSync, QueueState, SyncNotifier, merge_pending, merge_pending_at,
        notify_finished, recover_store_call,
    };
    use mypikpak_domain::error::DomainError;
    use std::collections::{BTreeSet, HashSet};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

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

    /// L10: a patch burst is debounced 2 s from its last request and a full
    /// sync request is never delayed.
    #[test]
    fn h0_l10_parents_sync_debounced() {
        let t0 = tokio::time::Instant::now();
        let mut queue = QueueState::default();
        merge_pending_at(
            &mut queue,
            "a",
            PendingSync::Parents {
                parents: HashSet::from(["p1".into()]),
                requested: BTreeSet::new(),
            },
            t0,
        );
        assert_eq!(queue.debounce_remaining(t0), Some(PARENTS_DEBOUNCE));
        // A second patch parent keeps the burst pending.
        merge_pending_at(
            &mut queue,
            "a",
            PendingSync::Parents {
                parents: HashSet::from(["p2".into()]),
                requested: BTreeSet::new(),
            },
            t0 + Duration::from_secs(1),
        );
        assert_eq!(
            queue.debounce_remaining(t0 + Duration::from_secs(1)),
            Some(PARENTS_DEBOUNCE)
        );
        assert_eq!(
            queue.debounce_remaining(t0 + Duration::from_secs(2)),
            Some(Duration::from_secs(1))
        );
        assert_eq!(queue.debounce_remaining(t0 + Duration::from_secs(3)), None);
        assert_eq!(
            queue.pending["a"],
            PendingSync::Parents {
                parents: HashSet::from(["p1".into(), "p2".into()]),
                requested: BTreeSet::new(),
            }
        );
        // A full sync clears the debounce.
        merge_pending_at(
            &mut queue,
            "a",
            PendingSync::Full {
                requested: BTreeSet::new(),
            },
            t0 + Duration::from_secs(1),
        );
        assert_eq!(queue.debounce_remaining(t0 + Duration::from_secs(1)), None);
        assert!(queue.has_full());
    }
}

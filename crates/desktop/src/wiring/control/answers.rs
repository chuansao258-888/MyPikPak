//! CLI-R12: keeps `request_id -> running or finished answer` per account so a
//! retried writing command returns the same result without running twice.
//! Each write runs as its own registered task; disconnecting stops waiting,
//! never the work itself.

use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use mypikpak_core::tasks::{TaskRegistry, TaskScope};
use mypikpak_domain::control::{
    ControlError, ControlErrorCode, ControlOutcome, ControlReply, ControlRequest,
};
use tokio::sync::watch;

use crate::limits::{CONTROL_ANSWER_KEEP, CONTROL_ANSWER_MAX_ENTRIES};

use super::{ControlGauge, ControlWorkGuard, errors::fixed_error};

/// Stores running and recently finished answers keyed by `request_id` for the
/// current account.
#[derive(Clone)]
pub struct AnswerStore {
    inner: Arc<Mutex<AnswerState>>,
    keep: Duration,
    max_entries: usize,
}

struct AnswerState {
    account: Option<String>,
    generation: u64,
    entries: HashMap<String, AnswerEntry>,
    /// FIFO of finished entries `(finished_at, request_id)` for TTL and cap eviction.
    finished_order: VecDeque<(Instant, String)>,
}

struct AnswerEntry {
    request: ControlRequest,
    status: EntryStatus,
}

enum EntryStatus {
    Running {
        tx: watch::Sender<Option<ControlReply>>,
    },
    Finished {
        reply: ControlReply,
        finished_at: Instant,
    },
}

enum StartOutcome {
    Ready(ControlReply),
    Conflict(ControlError),
    Wait(watch::Receiver<Option<ControlReply>>),
    Run {
        generation: u64,
        tx: watch::Sender<Option<ControlReply>>,
        rx: watch::Receiver<Option<ControlReply>>,
    },
}

impl Default for AnswerStore {
    // reuse-ignore: AnswerStore default uses the production keep and cap
    fn default() -> Self {
        Self::new()
    }
}

impl AnswerStore {
    /// Creates a store using the production limits (`CONTROL_ANSWER_KEEP`,
    /// `CONTROL_ANSWER_MAX_ENTRIES`).
    // reuse-ignore: AnswerStore with the production keep and cap
    pub fn new() -> Self {
        Self::with_limits(CONTROL_ANSWER_KEEP, CONTROL_ANSWER_MAX_ENTRIES)
    }

    /// Creates a store with explicit retention duration and entry limit.
    // reuse-ignore: AnswerStore with explicit keep and cap for tests
    pub fn with_limits(keep: Duration, max_entries: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(AnswerState {
                account: None,
                generation: 0,
                entries: HashMap::new(),
                finished_order: VecDeque::new(),
            })),
            keep,
            max_entries,
        }
    }

    /// Runs a writing request as a registered task of its own (CLI-R12), or
    /// waits for / reuses the answer already stored under `request_id` for the
    /// same account. Dropping the returned future stops waiting only; the
    /// work and its gauge guard continue until completion.
    #[allow(clippy::too_many_arguments)]
    // reuse-ignore: CLI-R12 request_id ledger around a write; ControlConnectionHandler::handle serves the connection
    pub async fn execute_write<F, Fut>(
        &self,
        account: Option<String>,
        request_id: String,
        request: ControlRequest,
        registry: &TaskRegistry,
        scope: TaskScope,
        gauge: &Arc<ControlGauge>,
        work: F,
    ) -> ControlReply
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = ControlReply> + Send + 'static,
    {
        let now = crate::wiring::monotonic_now();
        let outcome = self.lookup_or_insert(&account, &request_id, &request, now);
        match outcome {
            StartOutcome::Ready(reply) => reply,
            StartOutcome::Conflict(error) => ControlReply {
                account,
                outcome: ControlOutcome::Error(error),
            },
            StartOutcome::Wait(mut rx) => wait_for_reply(&mut rx, account).await,
            StartOutcome::Run {
                generation,
                tx,
                mut rx,
            } => {
                let mut guard = CompletionGuard {
                    inner: Arc::clone(&self.inner),
                    generation,
                    request_id,
                    account: account.clone(),
                    tx,
                    keep: self.keep,
                    max_entries: self.max_entries,
                    settled: false,
                    work_guard: Some(gauge.enter_request()),
                };
                drop(registry.spawn("control.write", scope, async move {
                    let reply = work().await;
                    guard.finish(reply);
                }));
                wait_for_reply(&mut rx, account).await
            }
        }
    }

    // reuse-ignore: CLI-R12 lookup or insert of a request_id answer
    fn lookup_or_insert(
        &self,
        account: &Option<String>,
        request_id: &str,
        request: &ControlRequest,
        now: Instant,
    ) -> StartOutcome {
        let mut state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        reconcile_account_locked(&mut state, account);
        prune_locked(&mut state, now, self.keep, self.max_entries);

        if let Some(entry) = state.entries.get(request_id) {
            if entry.request != *request {
                return StartOutcome::Conflict(ControlError::new(
                    ControlErrorCode::Usage,
                    "This request id was already used for a different request.",
                    "Use a new request id for each distinct command.",
                ));
            }
            return match &entry.status {
                EntryStatus::Finished { reply, .. } => StartOutcome::Ready(reply.clone()),
                EntryStatus::Running { tx } => StartOutcome::Wait(tx.subscribe()),
            };
        }

        let (tx, rx) = watch::channel(None);
        state.entries.insert(
            request_id.to_owned(),
            AnswerEntry {
                request: request.clone(),
                status: EntryStatus::Running { tx: tx.clone() },
            },
        );
        evict_over_cap_locked(&mut state, self.max_entries);
        StartOutcome::Run {
            generation: state.generation,
            tx,
            rx,
        }
    }

    #[cfg(test)]
    fn prune_at(&self, now: Instant) {
        let mut state = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        prune_locked(&mut state, now, self.keep, self.max_entries);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .len()
    }
}

/// Finishes a running write entry with `outcome_unknown` if its task is
/// cancelled or panics before recording an answer (CLI-R12).
struct CompletionGuard {
    inner: Arc<Mutex<AnswerState>>,
    generation: u64,
    request_id: String,
    account: Option<String>,
    tx: watch::Sender<Option<ControlReply>>,
    keep: Duration,
    max_entries: usize,
    settled: bool,
    work_guard: Option<ControlWorkGuard>,
}

impl CompletionGuard {
    fn finish(&mut self, reply: ControlReply) {
        self.settled = true;
        let finished_at = crate::wiring::monotonic_now();
        let _ = finish_entry_if_running(
            &self.inner,
            self.generation,
            &self.request_id,
            reply.clone(),
            finished_at,
            self.keep,
            self.max_entries,
        );
        let _ = self.tx.send_if_modified(|slot| {
            if slot.is_some() {
                return false;
            }
            *slot = Some(reply);
            true
        });
        drop(self.work_guard.take());
    }
}

impl Drop for CompletionGuard {
    fn drop(&mut self) {
        if !self.settled {
            self.settled = true;
            let reply = ControlReply {
                account: self.account.clone(),
                outcome: ControlOutcome::Error(fixed_error(ControlErrorCode::OutcomeUnknown)),
            };
            let finished_at = crate::wiring::monotonic_now();
            let _ = finish_entry_if_running(
                &self.inner,
                self.generation,
                &self.request_id,
                reply.clone(),
                finished_at,
                self.keep,
                self.max_entries,
            );
            let _ = self.tx.send_if_modified(|slot| {
                if slot.is_some() {
                    return false;
                }
                *slot = Some(reply);
                true
            });
        }
        drop(self.work_guard.take());
    }
}

// reuse-ignore: marks a running request_id answer finished in the same generation without overwriting
fn finish_entry_if_running(
    inner: &Arc<Mutex<AnswerState>>,
    generation: u64,
    request_id: &str,
    reply: ControlReply,
    finished_at: Instant,
    keep: Duration,
    max_entries: usize,
) -> bool {
    let mut state = inner.lock().unwrap_or_else(|error| error.into_inner());
    if state.generation != generation {
        return false;
    }
    let Some(entry) = state.entries.get_mut(request_id) else {
        return false;
    };
    if !matches!(entry.status, EntryStatus::Running { .. }) {
        return false;
    }
    entry.status = EntryStatus::Finished { reply, finished_at };
    state
        .finished_order
        .push_back((finished_at, request_id.to_owned()));
    prune_locked(&mut state, finished_at, keep, max_entries);
    true
}

// reuse-ignore: drops kept answers when the signed-in account changes
fn reconcile_account_locked(state: &mut AnswerState, account: &Option<String>) {
    if state.account != *account {
        state.account = account.clone();
        state.generation = state.generation.wrapping_add(1);
        state.entries.clear();
        state.finished_order.clear();
    }
}

// reuse-ignore: expires finished request_id answers past CONTROL_ANSWER_KEEP
fn prune_locked(state: &mut AnswerState, now: Instant, keep: Duration, max_entries: usize) {
    while let Some((finished_at, _)) = state.finished_order.front() {
        if now.saturating_duration_since(*finished_at) < keep {
            break;
        }
        let Some((ts, id)) = state.finished_order.pop_front() else {
            break;
        };
        remove_if_finished_at(&mut state.entries, &id, ts);
    }
    evict_over_cap_locked(state, max_entries);
}

// reuse-ignore: evicts oldest finished answers past CONTROL_ANSWER_MAX_ENTRIES
fn evict_over_cap_locked(state: &mut AnswerState, max_entries: usize) {
    while state.entries.len() > max_entries {
        let Some((ts, id)) = state.finished_order.pop_front() else {
            break;
        };
        remove_if_finished_at(&mut state.entries, &id, ts);
    }
}

// reuse-ignore: removes one finished request_id if its finish time still matches
fn remove_if_finished_at(
    entries: &mut HashMap<String, AnswerEntry>,
    id: &str,
    finished_at: Instant,
) {
    let matches = matches!(
        entries.get(id),
        Some(AnswerEntry {
            status: EntryStatus::Finished {
                finished_at: entry_ts,
                ..
            },
            ..
        }) if *entry_ts == finished_at
    );
    if matches {
        entries.remove(id);
    }
}

// reuse-ignore: waits for a running request_id answer; disconnect yields outcome_unknown
async fn wait_for_reply(
    rx: &mut watch::Receiver<Option<ControlReply>>,
    account: Option<String>,
) -> ControlReply {
    match rx.wait_for(Option::is_some).await {
        Ok(value) => value.as_ref().cloned().unwrap_or_else(|| ControlReply {
            account,
            outcome: ControlOutcome::Error(fixed_error(ControlErrorCode::OutcomeUnknown)),
        }),
        Err(_) => ControlReply {
            account,
            outcome: ControlOutcome::Error(fixed_error(ControlErrorCode::OutcomeUnknown)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiring::headless::BusyGauge;
    use mypikpak_domain::control::{ControlData, ControlWrite};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    fn mkdir_request(request_id: &str, path: &str) -> ControlRequest {
        ControlRequest::Mkdir {
            write: ControlWrite {
                request_id: request_id.to_owned(),
                dry_run: false,
            },
            path: path.to_owned(),
            parents: false,
        }
    }

    fn written_reply(account: Option<&str>, rows: u64) -> ControlReply {
        ControlReply {
            account: account.map(str::to_owned),
            outcome: ControlOutcome::Data(ControlData::Written {
                rows,
                dry_run: false,
            }),
        }
    }

    #[tokio::test]
    async fn cli_r12_the_same_request_id_gives_the_same_answer() {
        let store = AnswerStore::with_limits(Duration::from_secs(600), 2);
        let registry = TaskRegistry::new();
        let scope = TaskScope::named("test.answers");
        let gauge = ControlGauge::new();
        let runs = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());

        let req = mkdir_request("req-1", "/A");
        let first_runs = Arc::clone(&runs);
        let first_started = Arc::clone(&started);
        let first_release = Arc::clone(&release);
        let store_a = store.clone();
        let reg_a = registry.clone();
        let scope_a = scope.clone();
        let gauge_a = Arc::clone(&gauge);
        let req_a = req.clone();
        let first = tokio::spawn(async move {
            store_a
                .execute_write(
                    Some("acc-a".into()),
                    "req-1".into(),
                    req_a,
                    &reg_a,
                    scope_a,
                    &gauge_a,
                    move || async move {
                        first_runs.fetch_add(1, Ordering::AcqRel);
                        first_started.notify_one();
                        first_release.notified().await;
                        written_reply(Some("acc-a"), 1)
                    },
                )
                .await
        });

        started.notified().await;

        // Same id while running waits for the same result without starting a second task.
        let second_runs = Arc::clone(&runs);
        let store_b = store.clone();
        let reg_b = registry.clone();
        let scope_b = scope.clone();
        let gauge_b = Arc::clone(&gauge);
        let req_b = req.clone();
        let second = tokio::spawn(async move {
            store_b
                .execute_write(
                    Some("acc-a".into()),
                    "req-1".into(),
                    req_b,
                    &reg_b,
                    scope_b,
                    &gauge_b,
                    move || async move {
                        second_runs.fetch_add(1, Ordering::AcqRel);
                        written_reply(Some("acc-a"), 99)
                    },
                )
                .await
        });

        tokio::task::yield_now().await;
        release.notify_one();

        let reply_a = first.await.unwrap();
        let reply_b = second.await.unwrap();
        assert_eq!(reply_a, written_reply(Some("acc-a"), 1));
        assert_eq!(reply_b, reply_a);
        assert_eq!(runs.load(Ordering::Acquire), 1);

        // Same id after finish still returns the kept answer without running again.
        let third_runs = Arc::clone(&runs);
        let reply_c = store
            .execute_write(
                Some("acc-a".into()),
                "req-1".into(),
                req.clone(),
                &registry,
                scope.clone(),
                &gauge,
                move || async move {
                    third_runs.fetch_add(1, Ordering::AcqRel);
                    written_reply(Some("acc-a"), 2)
                },
            )
            .await;
        assert_eq!(reply_c, reply_a);
        assert_eq!(runs.load(Ordering::Acquire), 1);

        // Account switch discards old answers; same id runs fresh for acc-b.
        let fourth_runs = Arc::clone(&runs);
        let reply_d = store
            .execute_write(
                Some("acc-b".into()),
                "req-1".into(),
                req.clone(),
                &registry,
                scope.clone(),
                &gauge,
                move || async move {
                    fourth_runs.fetch_add(1, Ordering::AcqRel);
                    written_reply(Some("acc-b"), 3)
                },
            )
            .await;
        assert_eq!(reply_d, written_reply(Some("acc-b"), 3));
        assert_eq!(runs.load(Ordering::Acquire), 2);

        // Cap eviction keeps at most `max_entries` finished answers.
        for idx in 2..=3 {
            let id = format!("req-{idx}");
            let r = mkdir_request(&id, "/B");
            let _ = store
                .execute_write(
                    Some("acc-b".into()),
                    id,
                    r,
                    &registry,
                    scope.clone(),
                    &gauge,
                    || async { written_reply(Some("acc-b"), 1) },
                )
                .await;
        }
        assert_eq!(store.len(), 2);

        // TTL expiry removes finished answers after `CONTROL_ANSWER_KEEP`.
        let future_now = crate::wiring::monotonic_now() + Duration::from_secs(601);
        store.prune_at(future_now);
        assert_eq!(store.len(), 0);
    }

    #[tokio::test]
    async fn cli_r12_a_client_that_goes_away_does_not_end_the_work() {
        let store = AnswerStore::with_limits(Duration::from_secs(600), 16);
        let registry = TaskRegistry::new();
        let scope = TaskScope::named("test.answers.disconnect");
        let gauge = ControlGauge::new();
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let finished = Arc::new(Notify::new());
        let runs = Arc::new(AtomicUsize::new(0));

        let req = mkdir_request("req-bg", "/Bg");
        let work_runs = Arc::clone(&runs);
        let work_started = Arc::clone(&started);
        let work_release = Arc::clone(&release);
        let work_finished = Arc::clone(&finished);
        let client_store = store.clone();
        let client_reg = registry.clone();
        let client_scope = scope.clone();
        let client_gauge = Arc::clone(&gauge);
        let client_req = req.clone();
        let client = tokio::spawn(async move {
            client_store
                .execute_write(
                    Some("acc-a".into()),
                    "req-bg".into(),
                    client_req,
                    &client_reg,
                    client_scope,
                    &client_gauge,
                    move || async move {
                        work_runs.fetch_add(1, Ordering::AcqRel);
                        work_started.notify_one();
                        work_release.notified().await;
                        work_finished.notify_one();
                        written_reply(Some("acc-a"), 7)
                    },
                )
                .await
        });

        started.notified().await;
        assert_eq!(gauge.work_under_way(), 1);

        // Client disconnects: abort only the waiting task.
        client.abort();
        let _ = client.await;

        // Work and gauge stay active after the client is gone.
        tokio::task::yield_now().await;
        assert_eq!(gauge.work_under_way(), 1);

        release.notify_one();
        finished.notified().await;
        // Let the spawned task store the result and drop its gauge guard.
        while gauge.work_under_way() > 0 {
            tokio::task::yield_now().await;
        }
        assert_eq!(runs.load(Ordering::Acquire), 1);

        // A later retry with the same id gets the finished answer without re-running.
        let retry_runs = Arc::clone(&runs);
        let reply = store
            .execute_write(
                Some("acc-a".into()),
                "req-bg".into(),
                req,
                &registry,
                scope,
                &gauge,
                move || async move {
                    retry_runs.fetch_add(1, Ordering::AcqRel);
                    written_reply(Some("acc-a"), 999)
                },
            )
            .await;
        assert_eq!(reply, written_reply(Some("acc-a"), 7));
        assert_eq!(runs.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn cli_r12_the_same_id_with_another_request_is_refused() {
        let store = AnswerStore::with_limits(Duration::from_secs(600), 16);
        let registry = TaskRegistry::new();
        let scope = TaskScope::named("test.answers.conflict");
        let gauge = ControlGauge::new();
        let second_runs = Arc::new(AtomicUsize::new(0));

        let first = mkdir_request("req-same", "/First");
        let other = mkdir_request("req-same", "/Other");

        let reply_first = store
            .execute_write(
                Some("acc-a".into()),
                "req-same".into(),
                first,
                &registry,
                scope.clone(),
                &gauge,
                || async { written_reply(Some("acc-a"), 1) },
            )
            .await;
        assert_eq!(reply_first, written_reply(Some("acc-a"), 1));

        let check_runs = Arc::clone(&second_runs);
        let reply_other = store
            .execute_write(
                Some("acc-a".into()),
                "req-same".into(),
                other,
                &registry,
                scope,
                &gauge,
                move || async move {
                    check_runs.fetch_add(1, Ordering::AcqRel);
                    written_reply(Some("acc-a"), 2)
                },
            )
            .await;
        match reply_other.outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::Usage);
            }
            ControlOutcome::Data(_) => panic!("expected usage error"),
        }
        assert_eq!(second_runs.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn cli_r12_a_cancelled_write_answers_outcome_unknown() {
        let store = AnswerStore::with_limits(Duration::from_secs(600), 16);
        let registry = TaskRegistry::new();
        registry.open_account("acc-a");
        let scope = registry.account_scope("acc-a");
        let gauge = ControlGauge::new();
        let started = Arc::new(Notify::new());
        let runs = Arc::new(AtomicUsize::new(0));

        let req = mkdir_request("req-cancel", "/Cancel");
        let work_started = Arc::clone(&started);
        let work_runs = Arc::clone(&runs);
        let client_store = store.clone();
        let client_reg = registry.clone();
        let client_scope = scope.clone();
        let client_gauge = Arc::clone(&gauge);
        let client_req = req.clone();
        let client = tokio::spawn(async move {
            client_store
                .execute_write(
                    Some("acc-a".into()),
                    "req-cancel".into(),
                    client_req,
                    &client_reg,
                    client_scope,
                    &client_gauge,
                    move || async move {
                        work_runs.fetch_add(1, Ordering::AcqRel);
                        work_started.notify_one();
                        std::future::pending::<ControlReply>().await
                    },
                )
                .await
        });

        started.notified().await;
        assert_eq!(gauge.work_under_way(), 1);

        registry
            .transition_account(Some("acc-a"), None)
            .cancel_previous()
            .await;

        let reply = tokio::time::timeout(Duration::from_secs(2), client)
            .await
            .expect("waiting client must not hang")
            .unwrap();
        match reply.outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::OutcomeUnknown);
            }
            ControlOutcome::Data(_) => panic!("expected outcome_unknown"),
        }
        assert_eq!(gauge.work_under_way(), 0);

        // A later retry in the same generation gets outcome_unknown without running again.
        let retry_runs = Arc::clone(&runs);
        let retry = store
            .execute_write(
                Some("acc-a".into()),
                "req-cancel".into(),
                req,
                &registry,
                scope,
                &gauge,
                move || async move {
                    retry_runs.fetch_add(1, Ordering::AcqRel);
                    written_reply(Some("acc-a"), 1)
                },
            )
            .await;
        match retry.outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::OutcomeUnknown);
            }
            ControlOutcome::Data(_) => panic!("expected outcome_unknown on retry"),
        }
        assert_eq!(runs.load(Ordering::Acquire), 1);
    }
}

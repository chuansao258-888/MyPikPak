//! CLI-R12: keeps `request_id -> running or finished answer` per account so a
//! retried writing command returns the same result without running twice.
//! Each write runs as its own registered task; disconnecting stops waiting,
//! never the work itself. Rows emitted by the write are kept (up to
//! `CONTROL_ANSWER_MAX_ROWS`) and replayed to every connection that waits on it.

use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use mypikpak_core::tasks::{TaskRegistry, TaskScope};
use mypikpak_domain::{
    control::{
        ControlError, ControlErrorCode, ControlOutcome, ControlReply, ControlRequest, ControlRow,
    },
    limits::CONTROL_EVENT_MAX_ROWS,
};
use tokio::sync::watch;

use crate::limits::{CONTROL_ANSWER_KEEP, CONTROL_ANSWER_MAX_ENTRIES, CONTROL_ANSWER_MAX_ROWS};

use super::{
    ControlGauge, ControlWorkGuard,
    errors::fixed_error,
    read::{BoxFuture, EventSink},
};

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
    log: Arc<AnswerLog>,
    finished_at: Option<Instant>,
}

struct AnswerLogState {
    rows: Vec<ControlRow>,
    /// Latest `Changed` event per row id with its monotonic sequence number.
    changed: HashMap<String, (u64, ControlRow)>,
    next_change_seq: u64,
    reply: Option<ControlReply>,
}

struct AnswerLog {
    state: Mutex<AnswerLogState>,
    version_tx: watch::Sender<u64>,
}

impl AnswerLog {
    fn new() -> Arc<Self> {
        let (version_tx, _version_rx) = watch::channel(0);
        Arc::new(Self {
            state: Mutex::new(AnswerLogState {
                rows: Vec::new(),
                changed: HashMap::new(),
                next_change_seq: 0,
                reply: None,
            }),
            version_tx,
        })
    }

    fn push_rows(&self, incoming: Vec<ControlRow>) {
        if incoming.is_empty() {
            return;
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let room = CONTROL_ANSWER_MAX_ROWS.saturating_sub(state.rows.len());
        if room == 0 {
            return;
        }
        state.rows.extend(incoming.into_iter().take(room));
        self.version_tx.send_modify(|v| *v = v.wrapping_add(1));
    }

    fn push_changed(&self, row: ControlRow) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.next_change_seq = state.next_change_seq.wrapping_add(1);
        let seq = state.next_change_seq;
        if let Some(id) = row_id(&row) {
            state.changed.insert(id, (seq, row));
        } else {
            state.changed.insert(format!("__seq:{seq}"), (seq, row));
        }
        self.version_tx.send_modify(|v| *v = v.wrapping_add(1));
    }

    fn finish(&self, reply: ControlReply) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.reply.is_some() {
            return false;
        }
        state.reply = Some(reply);
        self.version_tx.send_modify(|v| *v = v.wrapping_add(1));
        true
    }
}

/// Sink handed to a writing command task. It records rows and the latest
/// changed event per id inside the command's [`AnswerLog`], and never blocks or
/// fails when a client disconnects (CLI-R12).
#[derive(Clone)]
pub struct AnswerSink {
    log: Arc<AnswerLog>,
}

impl EventSink for AnswerSink {
    // reuse-ignore: records write-command rows into AnswerLog so disconnected clients never stop the work
    fn send_rows(&mut self, rows: Vec<ControlRow>) -> BoxFuture<'_, bool> {
        self.log.push_rows(rows);
        Box::pin(async { true })
    }

    // reuse-ignore: records the latest changed row per id inside AnswerLog without growing memory
    fn send_changed(&mut self, row: ControlRow) -> BoxFuture<'_, bool> {
        self.log.push_changed(row);
        Box::pin(async { true })
    }

    // reuse-ignore: a write command outlives any single client, so its AnswerSink never closes
    fn closed(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(std::future::pending())
    }
}

enum StartOutcome {
    Conflict(ControlError),
    Attach(Arc<AnswerLog>),
    Run {
        generation: u64,
        log: Arc<AnswerLog>,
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
    /// same account. Every waiting connection receives the rows emitted so far
    /// and each new row. A slow or gone client never holds the work up.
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
        sink: &mut dyn EventSink,
        work: F,
    ) -> ControlReply
    where
        F: FnOnce(AnswerSink) -> Fut + Send + 'static,
        Fut: Future<Output = ControlReply> + Send + 'static,
    {
        let now = crate::wiring::monotonic_now();
        let outcome = self.lookup_or_insert(&account, &request_id, &request, now);
        match outcome {
            StartOutcome::Conflict(error) => ControlReply {
                account,
                outcome: ControlOutcome::Error(error),
            },
            StartOutcome::Attach(log) => tail_log(log, sink, account).await,
            StartOutcome::Run { generation, log } => {
                let write_sink = AnswerSink {
                    log: Arc::clone(&log),
                };
                let mut guard = CompletionGuard {
                    inner: Arc::clone(&self.inner),
                    generation,
                    request_id,
                    account: account.clone(),
                    log: Arc::clone(&log),
                    keep: self.keep,
                    max_entries: self.max_entries,
                    settled: false,
                    work_guard: Some(gauge.enter_request()),
                };
                drop(registry.spawn("control.write", scope, async move {
                    let reply = work(write_sink).await;
                    guard.finish(reply);
                }));
                tail_log(log, sink, account).await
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
            return StartOutcome::Attach(Arc::clone(&entry.log));
        }

        let log = AnswerLog::new();
        state.entries.insert(
            request_id.to_owned(),
            AnswerEntry {
                request: request.clone(),
                log: Arc::clone(&log),
                finished_at: None,
            },
        );
        evict_over_cap_locked(&mut state, self.max_entries);
        StartOutcome::Run {
            generation: state.generation,
            log,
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
    log: Arc<AnswerLog>,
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
            finished_at,
            self.keep,
            self.max_entries,
        );
        let _ = self.log.finish(reply);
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
                finished_at,
                self.keep,
                self.max_entries,
            );
            let _ = self.log.finish(reply);
        }
        drop(self.work_guard.take());
    }
}

// reuse-ignore: marks a running request_id answer finished in the same generation without overwriting
fn finish_entry_if_running(
    inner: &Arc<Mutex<AnswerState>>,
    generation: u64,
    request_id: &str,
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
    if entry.finished_at.is_some() {
        return false;
    }
    entry.finished_at = Some(finished_at);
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
            finished_at: Some(entry_ts),
            ..
        }) if *entry_ts == finished_at
    );
    if matches {
        entries.remove(id);
    }
}

// reuse-ignore: extracts a stable key for deduplicating Changed events per row id
fn row_id(row: &ControlRow) -> Option<String> {
    match row {
        ControlRow::Entry(r) => Some(format!("entry:{}", r.id.as_deref().unwrap_or(""))),
        ControlRow::Transfer(r) => Some(format!("transfer:{}", r.id)),
        ControlRow::Task(r) => Some(format!("task:{}", r.id)),
        ControlRow::Item(r) => Some(format!("item:{}", r.item)),
        ControlRow::Duplicate(r) => {
            Some(format!("duplicate:{}", r.entry.id.as_deref().unwrap_or("")))
        }
        ControlRow::Archive(r) => Some(format!("archive:{}", r.path)),
        ControlRow::History(r) => Some(format!("history:{}", r.entry.id.as_deref().unwrap_or(""))),
        ControlRow::Work(r) => Some(format!("work:{}", r.id)),
        ControlRow::Name(r) => Some(format!("name:{}", r.id)),
        ControlRow::Root(r) => Some(format!("root:{}", r.id)),
        ControlRow::Scrape(r) => Some(format!("scrape:{}", r.work)),
        ControlRow::Organize(r) => Some(format!("organize:{}", r.id)),
        ControlRow::Collection(r) => Some(format!("collection:{}", r.id)),
        ControlRow::Share(r) => Some(format!("share:{}", r.id)),
    }
}

// reuse-ignore: streams all rows and latest Changed events of a write AnswerLog to one client
async fn tail_log(
    log: Arc<AnswerLog>,
    sink: &mut dyn EventSink,
    account: Option<String>,
) -> ControlReply {
    let mut version_rx = log.version_tx.subscribe();
    let mut sent_rows = 0usize;
    let mut sent_change_seq = 0u64;
    let mut sink_alive = true;

    loop {
        let _seen = *version_rx.borrow_and_update();
        let (new_rows, mut new_changed, reply) = {
            let state = log.state.lock().unwrap_or_else(|error| error.into_inner());
            let new_rows = if sink_alive && sent_rows < state.rows.len() {
                state.rows[sent_rows..].to_vec()
            } else {
                Vec::new()
            };
            // Also beside the reply: the last change often comes together with it.
            let new_changed = if sink_alive {
                state
                    .changed
                    .values()
                    .filter(|(seq, _)| *seq > sent_change_seq)
                    .cloned()
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            (new_rows, new_changed, state.reply.clone())
        };

        if sink_alive && !new_rows.is_empty() {
            sent_rows += new_rows.len();
            let mut iter = new_rows.into_iter();
            loop {
                let chunk: Vec<ControlRow> = iter.by_ref().take(CONTROL_EVENT_MAX_ROWS).collect();
                if chunk.is_empty() {
                    break;
                }
                if !sink.send_rows(chunk).await {
                    sink_alive = false;
                    break;
                }
            }
        }

        if sink_alive && !new_changed.is_empty() {
            new_changed.sort_by_key(|(seq, _)| *seq);
            for (seq, row) in new_changed {
                sent_change_seq = sent_change_seq.max(seq);
                if !sink.send_changed(row).await {
                    sink_alive = false;
                    break;
                }
            }
        }

        if let Some(reply) = reply {
            return reply;
        }
        if !sink_alive {
            return ControlReply {
                account,
                outcome: ControlOutcome::Error(fixed_error(ControlErrorCode::OutcomeUnknown)),
            };
        }
        let changed = tokio::select! {
            result = version_rx.changed() => result,
            () = sink.closed() => {
                return ControlReply {
                    account,
                    outcome: ControlOutcome::Error(fixed_error(ControlErrorCode::OutcomeUnknown)),
                };
            }
        };
        if changed.is_err() {
            return ControlReply {
                account,
                outcome: ControlOutcome::Error(fixed_error(ControlErrorCode::OutcomeUnknown)),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiring::{control::NoopSink, headless::BusyGauge};
    use mypikpak_domain::{
        control::{ControlData, ControlWrite, EntryRow},
        drive::EntryCategory,
    };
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

    fn entry_row(id: &str) -> ControlRow {
        ControlRow::Entry(EntryRow {
            id: Some(id.to_owned()),
            name: format!("{id}.txt"),
            category: EntryCategory::Doc,
            path: Some(format!("/{id}.txt")),
            size_bytes: None,
            modified_at: None,
            purge_at: None,
            old_path: None,
            starred: None,
        })
    }

    #[derive(Default)]
    struct CollectingSink {
        rows: Vec<ControlRow>,
        changed: Vec<ControlRow>,
    }

    impl EventSink for CollectingSink {
        fn send_rows(&mut self, rows: Vec<ControlRow>) -> BoxFuture<'_, bool> {
            self.rows.extend(rows);
            Box::pin(async { true })
        }

        fn send_changed(&mut self, row: ControlRow) -> BoxFuture<'_, bool> {
            self.changed.push(row);
            Box::pin(async { true })
        }
    }

    struct FailingSink {
        fail_after: usize,
        seen: usize,
    }

    impl EventSink for FailingSink {
        fn send_rows(&mut self, rows: Vec<ControlRow>) -> BoxFuture<'_, bool> {
            self.seen += rows.len();
            let alive = self.seen <= self.fail_after;
            Box::pin(async move { alive })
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
            let mut sink = NoopSink;
            store_a
                .execute_write(
                    Some("acc-a".into()),
                    "req-1".into(),
                    req_a,
                    &reg_a,
                    scope_a,
                    &gauge_a,
                    &mut sink,
                    move |_| async move {
                        first_runs.fetch_add(1, Ordering::AcqRel);
                        first_started.notify_one();
                        first_release.notified().await;
                        written_reply(Some("acc-a"), 1)
                    },
                )
                .await
        });

        started.notified().await;

        let second_runs = Arc::clone(&runs);
        let store_b = store.clone();
        let reg_b = registry.clone();
        let scope_b = scope.clone();
        let gauge_b = Arc::clone(&gauge);
        let req_b = req.clone();
        let second = tokio::spawn(async move {
            let mut sink = NoopSink;
            store_b
                .execute_write(
                    Some("acc-a".into()),
                    "req-1".into(),
                    req_b,
                    &reg_b,
                    scope_b,
                    &gauge_b,
                    &mut sink,
                    move |_| async move {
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

        let third_runs = Arc::clone(&runs);
        let mut sink = NoopSink;
        let reply_c = store
            .execute_write(
                Some("acc-a".into()),
                "req-1".into(),
                req.clone(),
                &registry,
                scope.clone(),
                &gauge,
                &mut sink,
                move |_| async move {
                    third_runs.fetch_add(1, Ordering::AcqRel);
                    written_reply(Some("acc-a"), 2)
                },
            )
            .await;
        assert_eq!(reply_c, reply_a);
        assert_eq!(runs.load(Ordering::Acquire), 1);

        let fourth_runs = Arc::clone(&runs);
        let reply_d = store
            .execute_write(
                Some("acc-b".into()),
                "req-1".into(),
                req.clone(),
                &registry,
                scope.clone(),
                &gauge,
                &mut sink,
                move |_| async move {
                    fourth_runs.fetch_add(1, Ordering::AcqRel);
                    written_reply(Some("acc-b"), 3)
                },
            )
            .await;
        assert_eq!(reply_d, written_reply(Some("acc-b"), 3));
        assert_eq!(runs.load(Ordering::Acquire), 2);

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
                    &mut sink,
                    |_| async { written_reply(Some("acc-b"), 1) },
                )
                .await;
        }
        assert_eq!(store.len(), 2);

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
            let mut sink = NoopSink;
            client_store
                .execute_write(
                    Some("acc-a".into()),
                    "req-bg".into(),
                    client_req,
                    &client_reg,
                    client_scope,
                    &client_gauge,
                    &mut sink,
                    move |_| async move {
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

        client.abort();
        let _ = client.await;

        tokio::task::yield_now().await;
        assert_eq!(gauge.work_under_way(), 1);

        release.notify_one();
        finished.notified().await;
        while gauge.work_under_way() > 0 {
            tokio::task::yield_now().await;
        }
        assert_eq!(runs.load(Ordering::Acquire), 1);

        let retry_runs = Arc::clone(&runs);
        let mut sink = NoopSink;
        let reply = store
            .execute_write(
                Some("acc-a".into()),
                "req-bg".into(),
                req,
                &registry,
                scope,
                &gauge,
                &mut sink,
                move |_| async move {
                    retry_runs.fetch_add(1, Ordering::AcqRel);
                    written_reply(Some("acc-a"), 999)
                },
            )
            .await;
        assert_eq!(reply, written_reply(Some("acc-a"), 7));
        assert_eq!(runs.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn cli_r10_the_last_change_is_sent_beside_the_reply() {
        let store = AnswerStore::with_limits(Duration::from_secs(600), 16);
        let registry = TaskRegistry::new();
        let gauge = ControlGauge::new();
        let mut sink = CollectingSink::default();
        // No await between the change and the end: both are there at one look.
        let reply = store
            .execute_write(
                Some("acc-a".into()),
                "req-last".into(),
                mkdir_request("req-last", "/Last"),
                &registry,
                TaskScope::named("test.answers.last"),
                &gauge,
                &mut sink,
                |mut write_sink| async move {
                    write_sink.send_rows(vec![entry_row("r1")]).await;
                    write_sink.send_changed(entry_row("r1")).await;
                    written_reply(Some("acc-a"), 1)
                },
            )
            .await;
        assert_eq!(reply, written_reply(Some("acc-a"), 1));
        assert_eq!(sink.rows, vec![entry_row("r1")]);
        assert_eq!(sink.changed, vec![entry_row("r1")]);
    }

    #[tokio::test]
    async fn cli_r12_a_second_connection_gets_the_same_rows() {
        let store = AnswerStore::with_limits(Duration::from_secs(600), 16);
        let registry = TaskRegistry::new();
        let scope = TaskScope::named("test.answers.rows");
        let gauge = ControlGauge::new();
        let emitted_first = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let runs = Arc::new(AtomicUsize::new(0));
        let req = mkdir_request("req-rows", "/Rows");

        let work_runs = Arc::clone(&runs);
        let work_first = Arc::clone(&emitted_first);
        let work_release = Arc::clone(&release);
        let store_a = store.clone();
        let reg_a = registry.clone();
        let scope_a = scope.clone();
        let gauge_a = Arc::clone(&gauge);
        let req_a = req.clone();
        let first = tokio::spawn(async move {
            let mut sink = CollectingSink::default();
            let reply = store_a
                .execute_write(
                    Some("acc-a".into()),
                    "req-rows".into(),
                    req_a,
                    &reg_a,
                    scope_a,
                    &gauge_a,
                    &mut sink,
                    move |mut write_sink| async move {
                        work_runs.fetch_add(1, Ordering::AcqRel);
                        write_sink.send_rows(vec![entry_row("r1")]).await;
                        work_first.notify_one();
                        work_release.notified().await;
                        write_sink
                            .send_rows(vec![entry_row("r2"), entry_row("r3")])
                            .await;
                        written_reply(Some("acc-a"), 3)
                    },
                )
                .await;
            (reply, sink.rows)
        });

        emitted_first.notified().await;

        let store_b = store.clone();
        let reg_b = registry.clone();
        let scope_b = scope.clone();
        let gauge_b = Arc::clone(&gauge);
        let req_b = req.clone();
        let second = tokio::spawn(async move {
            let mut sink = CollectingSink::default();
            let reply = store_b
                .execute_write(
                    Some("acc-a".into()),
                    "req-rows".into(),
                    req_b,
                    &reg_b,
                    scope_b,
                    &gauge_b,
                    &mut sink,
                    |_| async { written_reply(Some("acc-a"), 99) },
                )
                .await;
            (reply, sink.rows)
        });

        tokio::task::yield_now().await;
        release.notify_one();

        let (reply_a, rows_a) = first.await.unwrap();
        let (reply_b, rows_b) = second.await.unwrap();
        let expected = vec![entry_row("r1"), entry_row("r2"), entry_row("r3")];
        assert_eq!(reply_a, written_reply(Some("acc-a"), 3));
        assert_eq!(reply_b, reply_a);
        assert_eq!(rows_a, expected);
        assert_eq!(rows_b, expected);

        let mut sink_c = CollectingSink::default();
        let reply_c = store
            .execute_write(
                Some("acc-a".into()),
                "req-rows".into(),
                req,
                &registry,
                scope,
                &gauge,
                &mut sink_c,
                |_| async { written_reply(Some("acc-a"), 100) },
            )
            .await;
        assert_eq!(reply_c, reply_a);
        assert_eq!(sink_c.rows, expected);
        assert_eq!(runs.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn cli_r12_a_lost_client_does_not_stop_the_rows() {
        let store = AnswerStore::with_limits(Duration::from_secs(600), 16);
        let registry = TaskRegistry::new();
        let scope = TaskScope::named("test.answers.lost_client");
        let gauge = ControlGauge::new();
        let req = mkdir_request("req-lost", "/Lost");

        let mut failing = FailingSink {
            fail_after: 0,
            seen: 0,
        };
        let _ = store
            .execute_write(
                Some("acc-a".into()),
                "req-lost".into(),
                req.clone(),
                &registry,
                scope.clone(),
                &gauge,
                &mut failing,
                |mut write_sink| async move {
                    assert!(write_sink.send_rows(vec![entry_row("a")]).await);
                    assert!(
                        write_sink
                            .send_rows(vec![entry_row("b"), entry_row("c")])
                            .await
                    );
                    written_reply(Some("acc-a"), 3)
                },
            )
            .await;

        while gauge.work_under_way() > 0 {
            tokio::task::yield_now().await;
        }

        let mut replay = CollectingSink::default();
        let reply = store
            .execute_write(
                Some("acc-a".into()),
                "req-lost".into(),
                req,
                &registry,
                scope,
                &gauge,
                &mut replay,
                |_| async { written_reply(Some("acc-a"), 99) },
            )
            .await;
        assert_eq!(reply, written_reply(Some("acc-a"), 3));
        assert_eq!(
            replay.rows,
            vec![entry_row("a"), entry_row("b"), entry_row("c")]
        );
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
        let mut sink = NoopSink;

        let reply_first = store
            .execute_write(
                Some("acc-a".into()),
                "req-same".into(),
                first,
                &registry,
                scope.clone(),
                &gauge,
                &mut sink,
                |_| async { written_reply(Some("acc-a"), 1) },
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
                &mut sink,
                move |_| async move {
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
            let mut sink = NoopSink;
            client_store
                .execute_write(
                    Some("acc-a".into()),
                    "req-cancel".into(),
                    client_req,
                    &client_reg,
                    client_scope,
                    &client_gauge,
                    &mut sink,
                    move |_| async move {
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

        let retry_runs = Arc::clone(&runs);
        let mut sink = NoopSink;
        let retry = store
            .execute_write(
                Some("acc-a".into()),
                "req-cancel".into(),
                req,
                &registry,
                scope,
                &gauge,
                &mut sink,
                move |_| async move {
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

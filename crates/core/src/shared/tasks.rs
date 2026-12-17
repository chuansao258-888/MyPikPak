//! Background task and poller entry point (BE-R4). Every spawned task and
//! interval/poll loop in core goes through `TaskRegistry` or the poller driver
//! here so cancellation, shutdown ordering and account-switch fencing stay in
//! one place.

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    io,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use tokio::{
    runtime::Handle,
    sync::watch,
    task::{AbortHandle, JoinHandle},
};

use crate::shared::sync::lock;

/// Grace period a cancelled task gets to stop cooperatively before the
/// registry falls back to aborting it.
const CANCEL_GRACE_WAIT: u64 = 250;

/// Cancellation group for a registered task. `Account` is the unit cancelled
/// on an account switch.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TaskScope {
    Global,
    Account(String),
    Named(String),
}

impl TaskScope {
    pub fn account(account: impl Into<String>) -> Self {
        Self::Account(account.into())
    }

    pub fn named(name: impl Into<String>) -> Self {
        Self::Named(name.into())
    }
}

/// Abortable, typed handle returned by `TaskRegistry::spawn`. The future's
/// output is preserved and `abort()`/`abort_handle()` stop the registered task.
pub type TaskHandle<T> = JoinHandle<T>;

type StopCallback = Box<dyn Fn() + Send + Sync>;

enum TaskEntry {
    Async {
        name: String,
        scope: TaskScope,
        cancel: watch::Sender<bool>,
        stopped: watch::Receiver<bool>,
        done: watch::Receiver<bool>,
        abort: AbortHandle,
    },
    Os {
        name: String,
        scope: TaskScope,
        stop: Option<StopCallback>,
        handle: std::thread::JoinHandle<()>,
    },
}

impl TaskEntry {
    fn is_done(&self) -> bool {
        match self {
            Self::Async { done, .. } => *done.borrow(),
            Self::Os { handle, .. } => handle.is_finished(),
        }
    }

    fn matches_scope(&self, scope: &TaskScope) -> bool {
        match self {
            Self::Async { scope: own, .. } | Self::Os { scope: own, .. } => own == scope,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Async { name, .. } | Self::Os { name, .. } => name,
        }
    }
}

#[derive(Default)]
struct RegistryState {
    tasks: Vec<TaskEntry>,
    closed_accounts: HashSet<String>,
    account_generations: HashMap<String, u64>,
}

impl RegistryState {
    fn is_account_closed(&self, scope: &TaskScope) -> bool {
        match scope {
            TaskScope::Account(account) => self.closed_accounts.contains(account),
            TaskScope::Global | TaskScope::Named(_) => false,
        }
    }
}

#[derive(Default)]
struct RegistryInner {
    runtime: OnceLock<Handle>,
    state: Mutex<RegistryState>,
}

/// Owns cancellation handles for spawned core tasks. `shutdown` cancels in
/// reverse registration order and waits for each task to stop. The runtime
/// handle is captured at construction (or on first spawn from a runtime
/// thread), so `spawn` also works from a plain OS thread.
#[derive(Clone)]
pub struct TaskRegistry {
    inner: Arc<RegistryInner>,
}

impl Default for TaskRegistry {
    fn default() -> Self {
        Self::new()
    }
}

struct DoneSignal(watch::Sender<bool>);

impl Drop for DoneSignal {
    fn drop(&mut self) {
        self.0.send_replace(true);
    }
}

async fn wait_cancelled(cancel: &mut watch::Receiver<bool>) {
    if cancel.wait_for(|cancelled| *cancelled).await.is_err() {
        // Only an explicit cancel cancels; dropping the registry/sender
        // detaches the task like the pre-BEF bare spawn did.
        std::future::pending::<()>().await;
    }
}

async fn run_registered<F>(
    fut: F,
    mut cancel: watch::Receiver<bool>,
    stopped: watch::Sender<bool>,
    done: watch::Sender<bool>,
) -> F::Output
where
    F: Future,
{
    let _done = DoneSignal(done);
    let out = {
        let mut fut = std::pin::pin!(fut);
        tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel) => None,
            out = &mut fut => Some(out),
        }
    };
    stopped.send_replace(true);
    match out {
        Some(out) => out,
        None => std::future::pending::<F::Output>().await,
    }
}

impl TaskRegistry {
    pub fn new() -> Self {
        let registry = Self {
            inner: Arc::new(RegistryInner::default()),
        };
        if let Ok(handle) = Handle::try_current() {
            let _ = registry.inner.runtime.set(handle);
        }
        registry
    }

    /// Creates a registry bound to an explicit host runtime handle.
    pub fn with_runtime(runtime: &Handle) -> Self {
        let registry = Self::new();
        let _ = registry.inner.runtime.set(runtime.clone());
        registry
    }

    /// Binds an explicit runtime handle when the registry was created outside
    /// a runtime context.
    pub fn bind_runtime(&self, runtime: &Handle) {
        let _ = self.inner.runtime.set(runtime.clone());
    }

    fn resolve_runtime(&self) -> Handle {
        if let Some(handle) = self.inner.runtime.get() {
            return handle.clone();
        }
        if let Ok(handle) = Handle::try_current() {
            let _ = self.inner.runtime.set(handle.clone());
            return handle;
        }
        Handle::current()
    }

    #[cfg(test)]
    fn runtime_handle(&self) -> Option<Handle> {
        self.inner.runtime.get().cloned()
    }

    /// Registers `fut` under `name` and `scope` on the stored runtime handle.
    /// Dropping the returned handle detaches the task, while
    /// `cancel_scope`/`shutdown` cancel it through the registry.
    pub fn spawn<F>(
        &self,
        name: impl Into<String>,
        scope: TaskScope,
        fut: F,
    ) -> TaskHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let runtime = self.resolve_runtime();
        self.spawn_on(&runtime, name, scope, fut)
    }

    /// Registers `fut` under `name` and `scope` on an explicit runtime handle
    /// (for callers that already hold one).
    pub fn spawn_on<F>(
        &self,
        runtime: &Handle,
        name: impl Into<String>,
        scope: TaskScope,
        fut: F,
    ) -> TaskHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let name = name.into();
        let mut state = lock(&self.inner.state);
        if state.is_account_closed(&scope) {
            drop(state);
            // Late spawn for a closed account: the future is dropped unpolled
            // and the handle is already cancelled.
            let handle = runtime.spawn(async move { std::future::pending::<F::Output>().await });
            handle.abort();
            return handle;
        }
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (stopped_tx, stopped_rx) = watch::channel(false);
        let (done_tx, done_rx) = watch::channel(false);
        let handle = runtime.spawn(run_registered(fut, cancel_rx, stopped_tx, done_tx));
        let entry = TaskEntry::Async {
            name,
            scope,
            cancel: cancel_tx,
            stopped: stopped_rx,
            done: done_rx,
            abort: handle.abort_handle(),
        };
        state.tasks.retain(|existing| !existing.is_done());
        state.tasks.push(entry);
        handle
    }

    /// Spawns an OS thread through the one thread launcher and registers its
    /// handle. OS entries without a stop callback are Global-only.
    pub fn spawn_os_thread<F>(
        &self,
        name: impl Into<String>,
        scope: TaskScope,
        f: F,
    ) -> io::Result<()>
    where
        F: FnOnce() + Send + 'static,
    {
        if scope != TaskScope::Global {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "OS thread without a stop callback must be Global",
            ));
        }
        self.spawn_os_thread_inner(name, scope, None, f)
    }

    /// Spawns an OS thread with a stop callback invoked by `cancel_scope` and
    /// `shutdown`; the callback must make the thread exit.
    pub fn spawn_os_thread_with_stop<F, S>(
        &self,
        name: impl Into<String>,
        scope: TaskScope,
        stop: S,
        f: F,
    ) -> io::Result<()>
    where
        F: FnOnce() + Send + 'static,
        S: Fn() + Send + Sync + 'static,
    {
        self.spawn_os_thread_inner(name, scope, Some(Box::new(stop)), f)
    }

    fn spawn_os_thread_inner<F>(
        &self,
        name: impl Into<String>,
        scope: TaskScope,
        stop: Option<StopCallback>,
        f: F,
    ) -> io::Result<()>
    where
        F: FnOnce() + Send + 'static,
    {
        let name = name.into();
        let handle = std::thread::Builder::new().name(name.clone()).spawn(f)?;
        let entry = TaskEntry::Os {
            name,
            scope,
            stop,
            handle,
        };
        let mut state = lock(&self.inner.state);
        state.tasks.retain(|existing| !existing.is_done());
        state.tasks.push(entry);
        Ok(())
    }

    /// Registers a named poller driven by `PollSpec` (idle stop, external stop
    /// predicate, per-tick next delay) and `tick`.
    pub fn spawn_poller<F, Fut>(
        &self,
        name: impl Into<String>,
        scope: TaskScope,
        spec: PollSpec,
        tick: F,
    ) -> TaskHandle<()>
    where
        F: FnMut(PollState) -> Fut + Send + 'static,
        Fut: Future<Output = PollTick> + Send + 'static,
    {
        self.spawn(name, scope, async move {
            let _ = run_poller(spec, tick).await;
        })
    }

    pub fn active_count(&self) -> usize {
        let mut state = lock(&self.inner.state);
        state.tasks.retain(|entry| !entry.is_done());
        state.tasks.len()
    }

    /// Names of the registered tasks that have not finished yet.
    pub fn active_names(&self) -> Vec<String> {
        let mut state = lock(&self.inner.state);
        state.tasks.retain(|entry| !entry.is_done());
        state
            .tasks
            .iter()
            .map(|entry| entry.name().to_owned())
            .collect()
    }

    fn take_scope(&self, scope: &TaskScope) -> Vec<TaskEntry> {
        let mut state = lock(&self.inner.state);
        let mut cancelled = Vec::new();
        let mut kept = Vec::with_capacity(state.tasks.len());
        for entry in state.tasks.drain(..) {
            if entry.matches_scope(scope) {
                cancelled.push(entry);
            } else if !entry.is_done() {
                kept.push(entry);
            }
        }
        state.tasks = kept;
        cancelled
    }

    /// Cancels every task registered under `scope` (account switch fence):
    /// signal, await cooperative stop with a grace timeout, then abort as the
    /// fallback. Returns the number of matching entries.
    pub async fn cancel_scope(&self, scope: &TaskScope) -> usize {
        let entries = self.take_scope(scope);
        let count = entries.len();
        for entry in entries.into_iter().rev() {
            stop_entry(entry).await;
        }
        count
    }

    /// Marks `account` closed for the per-account generation fence and cancels
    /// its scoped tasks. Late spawns for the closed account are rejected until
    /// `open_account` is called.
    pub async fn close_account(&self, account: &str) -> usize {
        {
            let mut state = lock(&self.inner.state);
            let generation = state
                .account_generations
                .entry(account.to_owned())
                .or_insert(0);
            *generation = generation.saturating_add(1);
            state.closed_accounts.insert(account.to_owned());
        }
        self.cancel_scope(&TaskScope::account(account)).await
    }

    /// Reopens `account` with a fresh generation so new scoped tasks spawn
    /// again. Returns the new generation.
    pub fn open_account(&self, account: &str) -> u64 {
        let mut state = lock(&self.inner.state);
        state.closed_accounts.remove(account);
        let generation = state
            .account_generations
            .entry(account.to_owned())
            .or_insert(0);
        *generation = generation.saturating_add(1);
        *generation
    }

    pub fn account_generation(&self, account: &str) -> u64 {
        let state = lock(&self.inner.state);
        state.account_generations.get(account).copied().unwrap_or(0)
    }

    /// Cancels all tasks in reverse registration order and waits for each to
    /// stop, so teardown order is deterministic. OS entries with a stop
    /// callback are stopped and joined.
    pub async fn shutdown(&self) {
        let entries = {
            let mut state = lock(&self.inner.state);
            std::mem::take(&mut state.tasks)
        };
        for entry in entries.into_iter().rev() {
            stop_entry(entry).await;
        }
    }
}

async fn stop_entry(entry: TaskEntry) {
    match entry {
        TaskEntry::Async {
            cancel,
            mut stopped,
            mut done,
            abort,
            ..
        } => {
            cancel.send_replace(true);
            let grace = Duration::from_millis(CANCEL_GRACE_WAIT);
            let cooperative = tokio::time::timeout(grace, async {
                let _ = stopped.wait_for(|stopped| *stopped).await;
            })
            .await
            .is_ok();
            if !cooperative {
                abort.abort();
            }
            // The cooperative branch parks after dropping the user future;
            // release that husk (an already finished task ignores this).
            abort.abort();
            let _ = tokio::time::timeout(grace, async {
                let _ = done.wait_for(|done| *done).await;
            })
            .await;
        }
        TaskEntry::Os { stop, handle, .. } => {
            if let Some(stop) = stop {
                stop();
                let _ = handle.join();
            }
        }
    }
}

/// Outcome of one poller tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollTick {
    Active,
    Idle,
    Stop,
}

/// Tick progress passed to the next-delay callback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PollState {
    /// Number of completed ticks.
    pub tick: u32,
    /// Consecutive ticks that returned `PollTick::Idle`.
    pub idle_ticks: u32,
}

pub type StopPredicate = Box<dyn Fn() -> bool + Send + Sync>;
pub type NextDelay = Box<dyn Fn(PollState) -> Option<u64> + Send + Sync>;

/// Poller configuration: base interval, idle stop, external stop predicate and
/// next-delay callback (`None` stops the poller).
pub struct PollSpec {
    pub interval_ms: u64,
    pub idle_stop: Option<u32>,
    pub stop: StopPredicate,
    pub next_delay: NextDelay,
}

impl PollSpec {
    pub fn new(interval_ms: u64) -> Self {
        Self {
            interval_ms,
            idle_stop: None,
            stop: Box::new(|| false),
            next_delay: Box::new(move |_| Some(interval_ms)),
        }
    }

    pub fn with_idle_stop(mut self, after_idle_ticks: u32) -> Self {
        self.idle_stop = Some(after_idle_ticks);
        self
    }

    pub fn with_stop(mut self, stop: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        self.stop = Box::new(stop);
        self
    }

    pub fn with_next_delay(
        mut self,
        next_delay: impl Fn(PollState) -> Option<u64> + Send + Sync + 'static,
    ) -> Self {
        self.next_delay = Box::new(next_delay);
        self
    }
}

/// Outcome of `run_poller`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollOutcome {
    Stopped,
    IdleStopped,
    Exhausted,
}

/// Named-poller driver: checks the stop predicate before each tick, honors
/// `idle_stop`, and waits the next-delay callback's delay between ticks.
pub async fn run_poller<F, Fut>(spec: PollSpec, mut tick: F) -> PollOutcome
where
    F: FnMut(PollState) -> Fut,
    Fut: Future<Output = PollTick>,
{
    let mut state = PollState::default();
    loop {
        if (spec.stop)() {
            return PollOutcome::Stopped;
        }
        let result = tick(state).await;
        state.tick = state.tick.saturating_add(1);
        match result {
            PollTick::Stop => return PollOutcome::Stopped,
            PollTick::Idle => {
                state.idle_ticks = state.idle_ticks.saturating_add(1);
                if spec
                    .idle_stop
                    .is_some_and(|limit| state.idle_ticks >= limit)
                {
                    return PollOutcome::IdleStopped;
                }
            }
            PollTick::Active => state.idle_ticks = 0,
        }
        let Some(delay_ms) = (spec.next_delay)(state) else {
            return PollOutcome::Exhausted;
        };
        if delay_ms > 0 {
            crate::shared::retry::sleep_ms(delay_ms).await;
        }
    }
}

pub type PollFuture<'a> = std::pin::Pin<Box<dyn Future<Output = PollTick> + Send + 'a>>;

/// Named-poller driver for steps that must borrow loop-local state (for
/// example a single-flight lane guard). Same semantics as `run_poller`.
pub async fn run_poller_with_state<S, F>(state: &mut S, spec: PollSpec, mut tick: F) -> PollOutcome
where
    S: Send,
    F: for<'a> FnMut(&'a mut S, PollState) -> PollFuture<'a>,
{
    let mut poll_state = PollState::default();
    loop {
        if (spec.stop)() {
            return PollOutcome::Stopped;
        }
        let result = tick(state, poll_state).await;
        poll_state.tick = poll_state.tick.saturating_add(1);
        match result {
            PollTick::Stop => return PollOutcome::Stopped,
            PollTick::Idle => {
                poll_state.idle_ticks = poll_state.idle_ticks.saturating_add(1);
                if spec
                    .idle_stop
                    .is_some_and(|limit| poll_state.idle_ticks >= limit)
                {
                    return PollOutcome::IdleStopped;
                }
            }
            PollTick::Active => poll_state.idle_ticks = 0,
        }
        let Some(delay_ms) = (spec.next_delay)(poll_state) else {
            return PollOutcome::Exhausted;
        };
        if delay_ms > 0 {
            crate::shared::retry::sleep_ms(delay_ms).await;
        }
    }
}

/// The single entry point for spawning into a `JoinSet` (BE-R4).
pub fn join_spawn<T>(
    set: &mut tokio::task::JoinSet<T>,
    fut: impl Future<Output = T> + Send + 'static,
) -> AbortHandle
where
    T: Send + 'static,
{
    set.spawn(fut)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
        time::Duration,
    };

    struct DropRecord {
        order: Arc<Mutex<Vec<&'static str>>>,
        label: &'static str,
    }

    impl Drop for DropRecord {
        fn drop(&mut self) {
            lock(&self.order).push(self.label);
        }
    }

    async fn pending_task(order: Arc<Mutex<Vec<&'static str>>>, label: &'static str) {
        let _record = DropRecord { order, label };
        std::future::pending::<()>().await;
    }

    #[tokio::test]
    async fn task_registry_shutdown_order() {
        let registry = Arc::new(TaskRegistry::default());
        let order = Arc::new(Mutex::new(Vec::new()));
        let _first = registry.spawn(
            "first",
            TaskScope::Global,
            pending_task(Arc::clone(&order), "first"),
        );
        let _second = registry.spawn(
            "second",
            TaskScope::Global,
            pending_task(Arc::clone(&order), "second"),
        );
        let _third = registry.spawn(
            "third",
            TaskScope::Global,
            pending_task(Arc::clone(&order), "third"),
        );
        tokio::task::yield_now().await;
        assert_eq!(registry.active_count(), 3);
        registry.shutdown().await;
        assert_eq!(*lock(&order), vec!["third", "second", "first"]);
        assert_eq!(registry.active_count(), 0);
    }

    #[tokio::test]
    async fn task_registry_cancel_scope_on_account_switch() {
        let registry = Arc::new(TaskRegistry::default());
        let order = Arc::new(Mutex::new(Vec::new()));
        let _account_a = registry.spawn(
            "account-a",
            TaskScope::account("acc-a"),
            pending_task(Arc::clone(&order), "a"),
        );
        let _account_b = registry.spawn(
            "account-b",
            TaskScope::account("acc-b"),
            pending_task(Arc::clone(&order), "b"),
        );
        let _global = registry.spawn(
            "global",
            TaskScope::Global,
            pending_task(Arc::clone(&order), "global"),
        );
        tokio::task::yield_now().await;
        assert_eq!(registry.active_count(), 3);
        let cancelled = registry.cancel_scope(&TaskScope::account("acc-a")).await;
        assert_eq!(cancelled, 1);
        let recorded = lock(&order).clone();
        assert!(recorded.contains(&"a"));
        assert!(!recorded.contains(&"b"));
        assert!(!recorded.contains(&"global"));
        assert_eq!(registry.active_count(), 2);
        registry.shutdown().await;
    }

    #[tokio::test]
    async fn task_registry_drop_does_not_cancel_detached_tasks() {
        let registry = TaskRegistry::default();
        let (proceed, wait) = tokio::sync::oneshot::channel::<()>();
        let finished = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&finished);
        let handle = registry.spawn("detached", TaskScope::Global, async move {
            let _ = wait.await;
            flag.store(true, Ordering::SeqCst);
        });
        drop(registry);
        tokio::task::yield_now().await;
        proceed.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect("task was cancelled by registry drop")
            .unwrap();
        assert!(finished.load(Ordering::SeqCst));
    }

    #[test]
    fn task_registry_spawn_from_os_thread() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("test runtime");
        let registry = TaskRegistry::with_runtime(runtime.handle());
        let ran = Arc::new(AtomicBool::new(false));
        let ran_in_os = Arc::clone(&ran);
        let spawning = std::thread::spawn(move || {
            assert!(
                Handle::try_current().is_err(),
                "plain OS thread has no tokio context"
            );
            let handle = registry.spawn("os-spawned", TaskScope::Global, async move {
                ran_in_os.store(true, Ordering::SeqCst);
                7_u32
            });
            runtime.block_on(async move {
                let value = tokio::time::timeout(Duration::from_secs(2), handle)
                    .await
                    .expect("task spawned from OS thread finishes")
                    .expect("task completes");
                assert_eq!(value, 7);
            });
        });
        spawning.join().expect("OS thread finishes");
        assert!(ran.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn task_registry_abort_handle_stops_entry() {
        let registry = TaskRegistry::default();
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stopped);
        let handle = registry.spawn("abortable", TaskScope::Global, async move {
            struct Mark(Arc<AtomicBool>);
            impl Drop for Mark {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let _mark = Mark(flag);
            std::future::pending::<()>().await;
        });
        tokio::task::yield_now().await;
        assert_eq!(registry.active_count(), 1);
        let abort = handle.abort_handle();
        abort.abort();
        let result = tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect("aborted entry resolves");
        assert!(result.is_err(), "entry must be cancelled");
        assert!(stopped.load(Ordering::SeqCst));
        assert_eq!(registry.active_count(), 0);
    }

    #[tokio::test]
    async fn account_switch_cancels_scoped_and_keeps_global() {
        let registry = TaskRegistry::default();
        let order = Arc::new(Mutex::new(Vec::new()));
        let _old = registry.spawn(
            "old-account",
            TaskScope::account("acc-old"),
            pending_task(Arc::clone(&order), "old"),
        );
        let _new = registry.spawn(
            "new-account",
            TaskScope::account("acc-new"),
            pending_task(Arc::clone(&order), "new"),
        );
        let _global = registry.spawn(
            "global",
            TaskScope::Global,
            pending_task(Arc::clone(&order), "global"),
        );
        registry.open_account("acc-new");
        tokio::task::yield_now().await;
        let cancelled = registry.close_account("acc-old").await;
        assert_eq!(cancelled, 1);
        let recorded = lock(&order).clone();
        assert_eq!(
            recorded,
            vec!["old"],
            "the old account task is awaited to a stop before close_account returns"
        );
        assert_eq!(registry.active_count(), 2);
        assert_eq!(lock(&order).len(), 1, "global and new account stay alive");
        registry.shutdown().await;
        let recorded = lock(&order).clone();
        assert!(recorded.contains(&"global"));
        assert!(recorded.contains(&"new"));
    }

    #[tokio::test]
    async fn late_spawn_for_closed_account_rejected() {
        let registry = TaskRegistry::default();
        registry.open_account("acc-closed");
        registry.close_account("acc-closed").await;
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let handle = registry.spawn("late", TaskScope::account("acc-closed"), async move {
            flag.store(true, Ordering::SeqCst);
        });
        let outcome = tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect("rejected spawn resolves");
        assert!(outcome.is_err(), "late spawn is rejected");
        assert!(!ran.load(Ordering::SeqCst), "rejected future never runs");
        assert_eq!(registry.active_count(), 0);

        registry.open_account("acc-closed");
        let reopened = Arc::new(AtomicBool::new(false));
        let reopened_flag = Arc::clone(&reopened);
        let accepted = registry.spawn("reopened", TaskScope::account("acc-closed"), async move {
            reopened_flag.store(true, Ordering::SeqCst);
        });
        accepted.await.expect("reopened account spawn completes");
        assert!(reopened.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn inflight_transfer_survives_account_switch() {
        let registry = TaskRegistry::default();
        let (engine_tx, engine_rx) = tokio::sync::oneshot::channel::<()>();
        let (worker_tx, worker_rx) = tokio::sync::oneshot::channel::<()>();
        let (retry_tx, retry_rx) = tokio::sync::oneshot::channel::<()>();
        let finished = Arc::new(AtomicUsize::new(0));
        let done = Arc::clone(&finished);
        let _engine = registry.spawn("transfer.engine", TaskScope::Global, async move {
            let _ = engine_rx.await;
            done.fetch_add(1, Ordering::SeqCst);
        });
        let done_worker = Arc::clone(&finished);
        let _worker = registry.spawn("transfer.worker", TaskScope::Global, async move {
            let _ = worker_rx.await;
            done_worker.fetch_add(1, Ordering::SeqCst);
        });
        let retry_sent = Arc::new(AtomicBool::new(false));
        let retry_flag = Arc::clone(&retry_sent);
        let _requeue = registry.spawn(
            "transfer.upload-auto-retry",
            TaskScope::Global,
            async move {
                let _ = retry_rx.await;
                retry_flag.store(true, Ordering::SeqCst);
            },
        );
        let _scoped = registry.spawn(
            "viewer.old-account",
            TaskScope::account("acc-transfer"),
            std::future::pending::<()>(),
        );
        registry.open_account("acc-transfer");
        tokio::task::yield_now().await;
        registry.close_account("acc-transfer").await;
        // The scoped viewer task is gone, while the in-flight transfer
        // engine/worker/requeue tasks (Global, epoch-fenced) are still live.
        let names = registry.active_names();
        assert!(names.iter().any(|name| name == "transfer.engine"));
        assert!(names.iter().any(|name| name == "transfer.worker"));
        assert!(
            names
                .iter()
                .any(|name| name == "transfer.upload-auto-retry")
        );
        assert!(!names.iter().any(|name| name == "viewer.old-account"));
        assert_eq!(finished.load(Ordering::SeqCst), 0);
        assert!(!retry_sent.load(Ordering::SeqCst));
        let _ = engine_tx.send(());
        let _ = worker_tx.send(());
        let _ = retry_tx.send(());
        for _ in 0..10 {
            if finished.load(Ordering::SeqCst) == 2 && retry_sent.load(Ordering::SeqCst) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(finished.load(Ordering::SeqCst), 2);
        assert!(retry_sent.load(Ordering::SeqCst));
        registry.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn poller_idle_stop_and_next_delay() {
        let started = tokio::time::Instant::now();
        let stamps = Arc::new(Mutex::new(Vec::new()));
        let ticks = Arc::new(Mutex::new(0u32));
        let registry = TaskRegistry::default();
        let recorded = Arc::clone(&stamps);
        let tick_counter = Arc::clone(&ticks);
        let handle = registry.spawn_poller(
            "idle-poller",
            TaskScope::Global,
            PollSpec::new(100)
                .with_idle_stop(2)
                .with_next_delay(|state| Some(u64::from(state.tick) * 50)),
            move |_state| {
                let recorded = Arc::clone(&recorded);
                let tick_counter = Arc::clone(&tick_counter);
                async move {
                    lock(&recorded).push(started.elapsed());
                    *lock(&tick_counter) += 1;
                    PollTick::Idle
                }
            },
        );
        let _ = handle.await;
        let stamps = lock(&stamps).clone();
        assert_eq!(*lock(&ticks), 2, "idle_stop stops after two idle ticks");
        assert_eq!(stamps.len(), 2);
        assert_eq!(stamps[0], Duration::from_millis(0));
        assert_eq!(stamps[1], Duration::from_millis(50));

        let stops = Arc::new(Mutex::new(0u32));
        let stop_flag = Arc::new(AtomicBool::new(true));
        let spec = PollSpec::new(10).with_stop({
            let flag = Arc::clone(&stop_flag);
            move || flag.load(Ordering::SeqCst)
        });
        let stop_counter = Arc::clone(&stops);
        let outcome = run_poller(spec, move |_| {
            let stop_counter = Arc::clone(&stop_counter);
            async move {
                *lock(&stop_counter) += 1;
                PollTick::Active
            }
        })
        .await;
        assert_eq!(outcome, PollOutcome::Stopped);
        assert_eq!(*lock(&stops), 0);
    }

    #[test]
    #[ignore = "release-profile micro benchmark; run with --release -- --ignored --nocapture"]
    fn bef_overhead_tasks() {
        const SPAWN_ITERS: u32 = 200;
        const SHUTDOWN_ITERS: u32 = 50;
        const SPAWN_BUDGET_NS: f64 = 50_000.0;
        const SHUTDOWN_BUDGET_NS: f64 = 500_000.0;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("benchmark runtime");
        let registry = TaskRegistry::with_runtime(runtime.handle());
        let mut best_spawn = Duration::MAX;
        for _ in 0..5 {
            let started = tokio::time::Instant::now();
            let handles: Vec<_> = (0..SPAWN_ITERS)
                .map(|_| registry.spawn("bef.spawn", TaskScope::Global, async {}))
                .collect();
            best_spawn = best_spawn.min(started.elapsed());
            runtime.block_on(async move {
                for handle in handles {
                    let _ = handle.await;
                }
            });
        }
        let spawn_ns = best_spawn.as_nanos() as f64 / f64::from(SPAWN_ITERS);
        println!("bef_overhead_tasks spawn: {spawn_ns:.1} ns/call best-of-5 ({SPAWN_ITERS}/batch)");
        assert!(
            spawn_ns < SPAWN_BUDGET_NS,
            "TaskRegistry::spawn exceeds {SPAWN_BUDGET_NS} ns budget: {spawn_ns:.1} ns"
        );

        let mut best_shutdown = Duration::MAX;
        for _ in 0..5 {
            let mut handles = Vec::with_capacity(SHUTDOWN_ITERS as usize);
            for _ in 0..SHUTDOWN_ITERS {
                handles.push(registry.spawn(
                    "bef.shutdown",
                    TaskScope::Global,
                    std::future::pending::<()>(),
                ));
            }
            runtime.block_on(async {
                tokio::task::yield_now().await;
            });
            let started = tokio::time::Instant::now();
            runtime.block_on(registry.shutdown());
            best_shutdown = best_shutdown.min(started.elapsed());
            for handle in handles {
                handle.abort();
            }
        }
        let shutdown_ns = best_shutdown.as_nanos() as f64 / f64::from(SHUTDOWN_ITERS);
        println!(
            "bef_overhead_tasks shutdown: {shutdown_ns:.1} ns/task best-of-5 ({SHUTDOWN_ITERS}/batch)"
        );
        assert!(
            shutdown_ns < SHUTDOWN_BUDGET_NS,
            "TaskRegistry::shutdown exceeds {SHUTDOWN_BUDGET_NS} ns/task budget: {shutdown_ns:.1} ns"
        );
    }

    #[test]
    fn task_registry_os_entry_stop_callback_and_scope_rule() {
        let registry = TaskRegistry::default();
        let stopped = Arc::new(AtomicBool::new(false));
        let observed = Arc::clone(&stopped);
        let _ = registry.spawn_os_thread("global-os", TaskScope::Global, || {});
        assert!(
            registry
                .spawn_os_thread("scoped-without-stop", TaskScope::account("a"), || {})
                .is_err(),
            "OS entry without a stop callback must be Global"
        );
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        registry
            .spawn_os_thread_with_stop(
                "stoppable-os",
                TaskScope::account("a"),
                move || {
                    let _ = tx.send(());
                },
                move || {
                    let _ = rx.recv();
                    observed.store(true, Ordering::SeqCst);
                },
            )
            .expect("stoppable OS thread starts");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            registry.shutdown().await;
        });
        assert!(stopped.load(Ordering::SeqCst));
        assert!(
            registry.runtime_handle().is_none(),
            "shutdown does not invent a runtime binding"
        );
    }
}

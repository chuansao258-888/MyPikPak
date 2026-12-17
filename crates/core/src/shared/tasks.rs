//! Background task and poller entry point (BE-R4). Every spawned task and
//! interval/poll loop in core goes through `TaskRegistry` or the poller driver
//! here so cancellation, shutdown ordering and account-switch fencing stay in
//! one place.

use std::{future::Future, sync::Arc};

use tokio::{
    sync::watch,
    task::{AbortHandle, JoinHandle},
};

use crate::shared::sync::lock;

/// Cancellation group for a registered task. `Account` is the unit cancelled
/// on an account switch.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TaskScope {
    Global,
    // TODO(BEF-P2): account-switch cancel_scope wiring is deferred to Phase 2.
    #[allow(dead_code)]
    Account(String),
    Named(String),
}

impl TaskScope {
    // TODO(BEF-P2): account-switch cancel_scope wiring is deferred to Phase 2.
    #[allow(dead_code)]
    pub fn account(account: impl Into<String>) -> Self {
        Self::Account(account.into())
    }

    pub fn named(name: impl Into<String>) -> Self {
        Self::Named(name.into())
    }
}

    // TODO(BEF-P2): account-switch cancel_scope wiring is deferred to Phase 2.
    #[allow(dead_code)]
enum TaskEntry {
    Async {
        name: String,
        scope: TaskScope,
        cancel: watch::Sender<bool>,
        done: watch::Receiver<bool>,
        abort: AbortHandle,
    },
    Os {
        name: String,
        scope: TaskScope,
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
}

#[derive(Default)]
struct RegistryInner {
    tasks: Vec<TaskEntry>,
}

/// Owns cancellation handles for spawned core tasks. `shutdown` cancels in
/// reverse registration order and waits for each task to stop.
#[derive(Clone, Default)]
pub struct TaskRegistry {
    inner: Arc<std::sync::Mutex<RegistryInner>>,
}

struct DoneSignal(watch::Sender<bool>);

impl Drop for DoneSignal {
    fn drop(&mut self) {
        let _ = self.0.send(true);
    }
}

async fn run_registered<F>(fut: F, mut cancel: watch::Receiver<bool>, done: watch::Sender<bool>)
where
    F: Future<Output = ()>,
{
    let _done = DoneSignal(done);
    tokio::select! {
        _ = fut => {}
        _ = async {
            // Only an explicit cancel cancels; dropping the registry/sender
            // detaches the task like the pre-BEF bare spawn did.
            if cancel.wait_for(|cancelled| *cancelled).await.is_err() {
                std::future::pending::<()>().await;
            }
        } => {}
    }
}

impl TaskRegistry {
    // TODO(BEF-P2): account-switch cancel_scope wiring is deferred to Phase 2.
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `fut` under `name` and `scope`; dropping the returned handle
    /// detaches the task, while `cancel_scope`/`shutdown` cancel it through the
    /// registry.
    pub fn spawn<F>(&self, name: impl Into<String>, scope: TaskScope, fut: F) -> JoinHandle<()>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (done_tx, done_rx) = watch::channel(false);
        let handle = tokio::spawn(run_registered(fut, cancel_rx, done_tx));
        let entry = TaskEntry::Async {
            name: name.into(),
            scope,
            cancel: cancel_tx,
            done: done_rx,
            abort: handle.abort_handle(),
        };
        let mut inner = lock(&self.inner);
        inner.tasks.retain(|existing| !existing.is_done());
        inner.tasks.push(entry);
        handle
    }

    /// Spawns an OS thread through the one thread launcher and registers its
    /// handle. OS threads keep their own stop flags; `shutdown` never blocks
    /// on them.
    pub fn spawn_os_thread<F>(
        &self,
        name: impl Into<String>,
        scope: TaskScope,
        f: F,
    ) -> std::io::Result<()>
    where
        F: FnOnce() + Send + 'static,
    {
        let name = name.into();
        let handle = std::thread::Builder::new().name(name.clone()).spawn(f)?;
        let entry = TaskEntry::Os {
            name,
            scope,
            handle,
        };
        let mut inner = lock(&self.inner);
        inner.tasks.retain(|existing| !existing.is_done());
        inner.tasks.push(entry);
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
    ) -> JoinHandle<()>
    where
        F: FnMut(PollState) -> Fut + Send + 'static,
        Fut: Future<Output = PollTick> + Send + 'static,
    {
        self.spawn(name, scope, async move {
            let _ = run_poller(spec, tick).await;
        })
    }

    // TODO(BEF-P2): account-switch cancel_scope wiring is deferred to Phase 2.
    #[allow(dead_code)]
    pub fn active_count(&self) -> usize {
        let mut inner = lock(&self.inner);
        inner.tasks.retain(|entry| !entry.is_done());
        inner.tasks.len()
    }

    /// Cancels every task registered under `scope` (account switch fence).
    // TODO(BEF-P2): account-switch cancel_scope wiring is deferred to Phase 2.
    #[allow(dead_code)]
    pub fn cancel_scope(&self, scope: &TaskScope) -> usize {
        let mut inner = lock(&self.inner);
        let mut cancelled = Vec::new();
        let mut kept = Vec::with_capacity(inner.tasks.len());
        for entry in inner.tasks.drain(..) {
            if entry.matches_scope(scope) {
                cancelled.push(entry);
            } else if !entry.is_done() {
                kept.push(entry);
            }
        }
        inner.tasks = kept;
        let count = cancelled.len();
        for entry in cancelled.into_iter().rev() {
            if let TaskEntry::Async { cancel, abort, .. } = entry {
                cancel.send_replace(true);
                abort.abort();
            }
        }
        count
    }

    /// Cancels all tasks in reverse registration order and waits for each to
    /// finish, so teardown order is deterministic.
    // TODO(BEF-P2): account-switch cancel_scope wiring is deferred to Phase 2.
    #[allow(dead_code)]
    pub async fn shutdown(&self) {
        let entries = {
            let mut inner = lock(&self.inner);
            std::mem::take(&mut inner.tasks)
        };
        for entry in entries.into_iter().rev() {
            if let TaskEntry::Async {
                name,
                cancel,
                mut done,
                abort,
                ..
            } = entry
            {
                let _ = &name;
                cancel.send_replace(true);
                abort.abort();
                let _ = done.wait_for(|finished| *finished).await;
            }
        }
    }
}

/// Outcome of one poller tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollTick {
    // TODO(BEF-P2): account-switch cancel_scope wiring is deferred to Phase 2.
    #[allow(dead_code)]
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
    // TODO(BEF-P2): account-switch cancel_scope wiring is deferred to Phase 2.
    #[allow(dead_code)]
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

    // TODO(BEF-P2): account-switch cancel_scope wiring is deferred to Phase 2.
    #[allow(dead_code)]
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
        sync::{Arc, Mutex},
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

    fn pending_task(
        order: Arc<Mutex<Vec<&'static str>>>,
        label: &'static str,
    ) -> impl Future<Output = ()> + Send + 'static {
        async move {
            let _record = DropRecord { order, label };
            std::future::pending::<()>().await;
        }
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
        let cancelled = registry.cancel_scope(&TaskScope::account("acc-a"));
        assert_eq!(cancelled, 1);
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if lock(&order).contains(&"a") {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("cancelled account task must stop");
        let recorded = lock(&order).clone();
        assert!(recorded.contains(&"a"));
        assert!(!recorded.contains(&"b"));
        assert!(!recorded.contains(&"global"));
        assert_eq!(registry.active_count(), 2);
        registry.cancel_scope(&TaskScope::Global);
        registry.shutdown().await;
    }

    #[tokio::test]
    async fn task_registry_drop_does_not_cancel_detached_tasks() {
        let registry = TaskRegistry::default();
        let (proceed, wait) = tokio::sync::oneshot::channel::<()>();
        let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&finished);
        let handle = registry.spawn("detached", TaskScope::Global, async move {
            let _ = wait.await;
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        drop(registry);
        tokio::task::yield_now().await;
        proceed.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect("task was cancelled by registry drop")
            .unwrap();
        assert!(finished.load(std::sync::atomic::Ordering::SeqCst));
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
        let stop_flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let spec = PollSpec::new(10).with_stop({
            let flag = Arc::clone(&stop_flag);
            move || flag.load(std::sync::atomic::Ordering::SeqCst)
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
}

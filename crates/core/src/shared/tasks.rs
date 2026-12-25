//! Background task and poller entry point (BE-R4). Every spawned task and
//! interval/poll loop in core goes through `TaskRegistry` or the poller driver
//! here so cancellation, shutdown ordering and account-switch fencing stay in
//! one place.

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    io,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
    task::{Context, Poll},
    time::Duration,
};

use tokio::{
    runtime::Handle,
    sync::watch,
    task::{AbortHandle, JoinHandle},
};

use crate::{limits, shared::sync::lock};

/// Fenced identity captured for an account operation. A spawn carrying a
/// fence whose account is closed or whose generation is stale is rejected.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AccountFence {
    account: String,
    generation: u64,
}

impl AccountFence {
    pub fn account(&self) -> &str {
        &self.account
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// Cancellation group for a registered task. `Account` carries the fence
/// captured when the operation started and is the unit cancelled on an
/// account switch.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TaskScope {
    Global,
    Account(AccountFence),
    Named(String),
}

impl TaskScope {
    pub fn account(fence: AccountFence) -> Self {
        Self::Account(fence)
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

    fn scope_account(&self) -> Option<&str> {
        let scope = match self {
            Self::Async { scope, .. } | Self::Os { scope, .. } => scope,
        };
        match scope {
            TaskScope::Account(fence) => Some(fence.account()),
            TaskScope::Global | TaskScope::Named(_) => None,
        }
    }
}

#[derive(Default)]
struct RegistryState {
    tasks: Vec<TaskEntry>,
    closed_accounts: HashSet<String>,
    account_generations: HashMap<String, u64>,
    active_account: Option<AccountFence>,
}

impl RegistryState {
    fn generation(&self, account: &str) -> u64 {
        self.account_generations.get(account).copied().unwrap_or(0)
    }

    fn accepts(&self, scope: &TaskScope) -> bool {
        match scope {
            TaskScope::Global | TaskScope::Named(_) => true,
            TaskScope::Account(fence) => {
                !self.closed_accounts.contains(&fence.account)
                    && self.generation(&fence.account) == fence.generation
            }
        }
    }

    fn open_locked(&mut self, account: &str) -> AccountFence {
        self.closed_accounts.remove(account);
        AccountFence {
            account: account.to_owned(),
            generation: self.generation(account),
        }
    }

    /// Marks `account` closed and advances its generation under the caller's
    /// lock, returning every entry registered for that account.
    fn close_locked(&mut self, account: &str) -> Vec<TaskEntry> {
        let generation = self
            .account_generations
            .entry(account.to_owned())
            .or_insert(0);
        *generation = generation.saturating_add(1);
        self.closed_accounts.insert(account.to_owned());
        if self
            .active_account
            .as_ref()
            .is_some_and(|fence| fence.account == account)
        {
            self.active_account = None;
        }
        self.take_account(account)
    }

    fn take_account(&mut self, account: &str) -> Vec<TaskEntry> {
        let mut taken = Vec::new();
        let mut kept = Vec::with_capacity(self.tasks.len());
        for entry in self.tasks.drain(..) {
            if entry.scope_account() == Some(account) {
                taken.push(entry);
            } else if !entry.is_done() {
                kept.push(entry);
            }
        }
        self.tasks = kept;
        taken
    }
}

/// BE-R4 blocking-task entry: the only workspace call to
/// `tokio::task::spawn_blocking`.
#[allow(clippy::disallowed_methods, reason = "BE-R4 entry point")]
pub fn spawn_blocking<F, R>(f: F) -> JoinHandle<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    tokio::task::spawn_blocking(f)
}

#[derive(Default)]
struct RegistryInner {
    runtime: OnceLock<Handle>,
    state: Mutex<RegistryState>,
    #[cfg(any(test, feature = "test-support"))]
    fail_os_spawn: std::sync::atomic::AtomicBool,
}

/// Owns cancellation handles for spawned core tasks. `shutdown` signals every
/// task concurrently and waits until a global deadline. The runtime handle is
/// captured at construction (or on first spawn from a runtime thread), so
/// `spawn` also works from a plain OS thread.
#[derive(Clone)]
pub struct TaskRegistry {
    inner: Arc<RegistryInner>,
}

/// Result of an atomic account transition: the new active fence and the
/// entries taken out for the previous account, which the caller awaits after
/// the transition lock is released.
pub struct AccountTransition {
    cancelled: Vec<TaskEntry>,
    active: Option<AccountFence>,
}

impl AccountTransition {
    pub fn active(&self) -> Option<&AccountFence> {
        self.active.as_ref()
    }

    /// Cancels and awaits the previous account's taken entries.
    pub async fn cancel_previous(self) -> usize {
        let count = self.cancelled.len();
        stop_entries(
            self.cancelled,
            crate::shared::clock::monotonic_now()
                + Duration::from_millis(limits::SHUTDOWN_DEADLINE_MS),
        )
        .await;
        count
    }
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
        Self::with_optional_runtime(Handle::try_current().ok())
    }

    fn with_optional_runtime(runtime: Option<Handle>) -> Self {
        let registry = Self {
            inner: Arc::new(RegistryInner::default()),
        };
        if let Some(runtime) = runtime {
            let _ = registry.inner.runtime.set(runtime);
        }
        registry
    }

    /// Creates a registry bound to an explicit host runtime handle.
    pub fn with_runtime(runtime: &Handle) -> Self {
        Self::with_optional_runtime(Some(runtime.clone()))
    }

    /// Test-support hook: makes the next OS-thread spawn report an error so
    /// callers can prove the error is propagated instead of swallowed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fail_next_os_spawn_for_test(&self) {
        self.inner
            .fail_os_spawn
            .store(true, std::sync::atomic::Ordering::SeqCst);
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

    /// `spawn` for a caller that has to know when its task was refused: `None`
    /// when the account of `scope` is closed or its generation is stale.
    pub fn try_spawn<F>(
        &self,
        name: impl Into<String>,
        scope: TaskScope,
        fut: F,
    ) -> Option<TaskHandle<F::Output>>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.register(&self.resolve_runtime(), name.into(), scope, fut)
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
        self.register(runtime, name.into(), scope, fut)
            .unwrap_or_else(|| {
                // Late spawn for a closed account or stale generation: the
                // future is dropped unpolled and the handle is already
                // cancelled.
                let handle =
                    runtime.spawn(async move { std::future::pending::<F::Output>().await });
                handle.abort();
                handle
            })
    }

    fn register<F>(
        &self,
        runtime: &Handle,
        name: String,
        scope: TaskScope,
        fut: F,
    ) -> Option<TaskHandle<F::Output>>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let mut state = lock(&self.inner.state);
        if !state.accepts(&scope) {
            return None;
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
        Some(handle)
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
        let mut state = lock(&self.inner.state);
        if !state.accepts(&scope) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "account scope is closed or stale",
            ));
        }
        #[cfg(any(test, feature = "test-support"))]
        if self
            .inner
            .fail_os_spawn
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            return Err(io::Error::other("injected os-thread spawn failure"));
        }
        let handle = std::thread::Builder::new().name(name.clone()).spawn(f)?;
        let entry = TaskEntry::Os {
            name,
            scope,
            stop,
            handle,
        };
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
    /// signal all matching entries concurrently, await cooperative stop with a
    /// grace timeout, then abort as the fallback, bounded by the global
    /// deadline. Returns the number of matching entries.
    pub async fn cancel_scope(&self, scope: &TaskScope) -> usize {
        let entries = self.take_scope(scope);
        let count = entries.len();
        stop_entries(
            entries,
            crate::shared::clock::monotonic_now()
                + Duration::from_millis(limits::SHUTDOWN_DEADLINE_MS),
        )
        .await;
        count
    }

    /// Marks `account` closed and cancels its scoped tasks atomically under
    /// one lock acquisition before awaiting their stop. Late spawns for the
    /// closed account are rejected until it is opened again.
    pub async fn close_account(&self, account: &str) -> usize {
        let entries = {
            let mut state = lock(&self.inner.state);
            state.close_locked(account)
        };
        let count = entries.len();
        stop_entries(
            entries,
            crate::shared::clock::monotonic_now()
                + Duration::from_millis(limits::SHUTDOWN_DEADLINE_MS),
        )
        .await;
        count
    }

    /// Atomically marks `previous` closed, opens `next` and points the active
    /// scope at `next` under one lock, taking the previous account's tasks for
    /// the caller to await after the lock is released.
    pub fn transition_account(
        &self,
        previous: Option<&str>,
        next: Option<&str>,
    ) -> AccountTransition {
        let mut state = lock(&self.inner.state);
        let mut cancelled = Vec::new();
        if previous != next {
            if let Some(previous) = previous {
                cancelled = state.close_locked(previous);
            }
            match next {
                Some(account) => {
                    let fence = state.open_locked(account);
                    state.active_account = Some(fence);
                }
                None => state.active_account = None,
            }
        } else if let Some(account) = next {
            let matches_active = state.active_account.as_ref().is_some_and(|fence| {
                fence.account == account && fence.generation == state.generation(account)
            });
            if !matches_active {
                // Same-account transition (e.g. refresh): keep the active
                // fence aligned without cancelling or bumping its generation.
                let fence = state.open_locked(account);
                state.active_account = Some(fence);
            }
        }
        let active = state.active_account.clone();
        AccountTransition { cancelled, active }
    }

    /// Closes `previous`, opens `next`, sets the active account and then
    /// awaits the previous account's cancellation. Returns the number of
    /// cancelled entries.
    pub async fn switch_account(&self, previous: Option<&str>, next: Option<&str>) -> usize {
        let transition = self.transition_account(previous, next);
        transition.cancel_previous().await
    }

    /// Reopens `account` and returns the fence new scoped tasks must carry.
    pub fn open_account(&self, account: &str) -> AccountFence {
        let mut state = lock(&self.inner.state);
        state.open_locked(account)
    }

    pub fn account_generation(&self, account: &str) -> u64 {
        let state = lock(&self.inner.state);
        state.generation(account)
    }

    /// Fence for an operation that started for `account`, captured now.
    pub fn account_scope(&self, account: &str) -> TaskScope {
        let state = lock(&self.inner.state);
        TaskScope::Account(AccountFence {
            account: account.to_owned(),
            generation: state.generation(account),
        })
    }

    /// Scope for the currently active account, or `Global` when signed out.
    pub fn active_scope(&self) -> TaskScope {
        let state = lock(&self.inner.state);
        match &state.active_account {
            Some(fence) => TaskScope::Account(fence.clone()),
            None => TaskScope::Global,
        }
    }

    pub fn active_fence(&self) -> Option<AccountFence> {
        let state = lock(&self.inner.state);
        state.active_account.clone()
    }

    /// Cancels every entry concurrently and waits until the global shutdown
    /// deadline. OS entries with a stop callback are stopped and awaited
    /// without an unbounded join; anything still running at the deadline is
    /// detached.
    pub async fn shutdown(&self) {
        let entries = {
            let mut state = lock(&self.inner.state);
            std::mem::take(&mut state.tasks)
        };
        stop_entries(
            entries,
            crate::shared::clock::monotonic_now()
                + Duration::from_millis(limits::SHUTDOWN_DEADLINE_MS),
        )
        .await;
    }
}

struct AbortGuard(Option<AbortHandle>);

impl AbortGuard {
    fn abort(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

impl Drop for AbortGuard {
    fn drop(&mut self) {
        self.abort();
    }
}

async fn stop_async_entry(
    mut stopped: watch::Receiver<bool>,
    mut done: watch::Receiver<bool>,
    abort: AbortHandle,
    deadline: tokio::time::Instant,
) {
    let mut guard = AbortGuard(Some(abort));
    let grace_deadline = deadline.min(
        crate::shared::clock::monotonic_now() + Duration::from_millis(limits::CANCEL_GRACE_WAIT_MS),
    );
    let _ = tokio::time::timeout_at(grace_deadline, async {
        let _ = stopped.wait_for(|stopped| *stopped).await;
    })
    .await;
    // Release the parked cooperative husk or abort the non-cooperative task.
    guard.abort();
    let _ = tokio::time::timeout_at(deadline, async {
        let _ = done.wait_for(|done| *done).await;
    })
    .await;
}

async fn stop_os_entry(handle: std::thread::JoinHandle<()>, deadline: tokio::time::Instant) {
    let spec = PollSpec::new(limits::OS_STOP_POLL_INTERVAL_MS);
    let _ = run_poller(spec, |_state| {
        let finished = handle.is_finished() || crate::shared::clock::monotonic_now() >= deadline;
        async move {
            if finished {
                PollTick::Stop
            } else {
                PollTick::Idle
            }
        }
    })
    .await;
    if handle.is_finished() {
        let _ = handle.join();
    }
    // Otherwise detach: never block exit on an OS thread that ignored stop().
}

struct JoinAll(Vec<Pin<Box<dyn Future<Output = ()> + Send + 'static>>>);

impl Future for JoinAll {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let this = self.as_mut().get_mut();
        let mut index = 0;
        while index < this.0.len() {
            if this.0[index].as_mut().poll(cx).is_ready() {
                let _finished = this.0.swap_remove(index);
            } else {
                index += 1;
            }
        }
        if this.0.is_empty() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

/// Signals all entries up front so stops run concurrently, then waits until
/// every entry stops or the global deadline passes.
async fn stop_entries(entries: Vec<TaskEntry>, deadline: tokio::time::Instant) {
    let mut waits: Vec<Pin<Box<dyn Future<Output = ()> + Send + 'static>>> =
        Vec::with_capacity(entries.len());
    for entry in entries.into_iter().rev() {
        match entry {
            TaskEntry::Async {
                cancel,
                stopped,
                done,
                abort,
                ..
            } => {
                cancel.send_replace(true);
                waits.push(Box::pin(stop_async_entry(stopped, done, abort, deadline)));
            }
            TaskEntry::Os { stop, handle, .. } => match stop {
                Some(stop) => {
                    stop();
                    waits.push(Box::pin(stop_os_entry(handle, deadline)));
                }
                // An OS entry without a stop callback is detached, matching
                // the pre-BEF non-blocking shutdown.
                None => drop(handle),
            },
        }
    }
    if waits.is_empty() {
        return;
    }
    let _ = tokio::time::timeout_at(deadline, JoinAll(waits)).await;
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

/// Services that own a task registry slot and accept a shared host-wide
/// registry through the one `with_tasks` builder.
pub trait WithTasks: Sized {
    fn task_registry_mut(&mut self) -> &mut TaskRegistry;

    /// Shares a host-wide task registry so exit teardown stops this service's
    /// background tasks with the rest of the app.
    fn with_tasks(mut self, tasks: TaskRegistry) -> Self {
        *self.task_registry_mut() = tasks;
        self
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::{TaskRegistry, TaskScope};

    /// Spawns `held` inside a pending task on a fresh registry, lets it start,
    /// then cancels the global scope so task cancellation drops `held`'s guard.
    pub(crate) async fn cancel_pending_task<T: Send + 'static>(name: &str, held: T) {
        let registry = TaskRegistry::default();
        let _handle = registry.spawn(name, TaskScope::Global, async move {
            let _held = held;
            std::future::pending::<()>().await;
        });
        tokio::task::yield_now().await;
        registry.cancel_scope(&TaskScope::Global).await;
    }
}

#[cfg(test)]
#[path = "../../tests/support/budget.rs"]
mod budget_support;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        future::Future,
        pin::Pin,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
        task::{Context, Poll},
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
        let recorded = lock(&order).clone();
        assert_eq!(recorded.len(), 3);
        for label in ["first", "second", "third"] {
            assert!(recorded.contains(&label), "{recorded:?}");
        }
        assert_eq!(registry.active_count(), 0);
    }

    #[tokio::test]
    async fn task_registry_cancel_scope_on_account_switch() {
        let registry = Arc::new(TaskRegistry::default());
        let order = Arc::new(Mutex::new(Vec::new()));
        let fence_a = registry.open_account("acc-a");
        let fence_b = registry.open_account("acc-b");
        let _account_a = registry.spawn(
            "account-a",
            TaskScope::account(fence_a.clone()),
            pending_task(Arc::clone(&order), "a"),
        );
        let _account_b = registry.spawn(
            "account-b",
            TaskScope::account(fence_b),
            pending_task(Arc::clone(&order), "b"),
        );
        let _global = registry.spawn(
            "global",
            TaskScope::Global,
            pending_task(Arc::clone(&order), "global"),
        );
        tokio::task::yield_now().await;
        assert_eq!(registry.active_count(), 3);
        let cancelled = registry.cancel_scope(&TaskScope::account(fence_a)).await;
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
    async fn with_runtime_binds_explicit_handle_not_current() {
        let current_id = Handle::current().id();
        let second = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("second runtime");
        let registry = TaskRegistry::with_runtime(second.handle());
        let stored = registry
            .runtime_handle()
            .expect("explicit runtime handle is stored");
        assert_eq!(stored.id(), second.handle().id());
        assert_ne!(stored.id(), current_id);
        let (tx, rx) = tokio::sync::oneshot::channel();
        let _handle = registry.spawn("explicit-runtime", TaskScope::Global, async move {
            let _ = tx.send(Handle::current().id());
        });
        let observed = tokio::time::timeout(Duration::from_secs(2), rx)
            .await
            .expect("task spawned on explicit runtime runs")
            .expect("task reports its runtime");
        assert_eq!(observed, second.handle().id());
        second.shutdown_background();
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
        let fence_old = registry.open_account("acc-old");
        let fence_new = registry.open_account("acc-new");
        let _old = registry.spawn(
            "old-account",
            TaskScope::account(fence_old),
            pending_task(Arc::clone(&order), "old"),
        );
        let _new = registry.spawn(
            "new-account",
            TaskScope::account(fence_new),
            pending_task(Arc::clone(&order), "new"),
        );
        let _global = registry.spawn(
            "global",
            TaskScope::Global,
            pending_task(Arc::clone(&order), "global"),
        );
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
        let closed_fence = registry.open_account("acc-closed");
        registry.close_account("acc-closed").await;
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let handle = registry.spawn("late", TaskScope::account(closed_fence), async move {
            flag.store(true, Ordering::SeqCst);
        });
        let outcome = tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect("rejected spawn resolves");
        assert!(outcome.is_err(), "late spawn is rejected");
        assert!(!ran.load(Ordering::SeqCst), "rejected future never runs");
        assert_eq!(registry.active_count(), 0);

        let reopened_fence = registry.open_account("acc-closed");
        let reopened = Arc::new(AtomicBool::new(false));
        let reopened_flag = Arc::clone(&reopened);
        let accepted = registry.spawn("reopened", TaskScope::account(reopened_fence), async move {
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
        let transfer_fence = registry.open_account("acc-transfer");
        let _scoped = registry.spawn(
            "viewer.old-account",
            TaskScope::account(transfer_fence),
            std::future::pending::<()>(),
        );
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
    #[ignore = "perf: release-profile micro benchmark"]
    fn bef_overhead_tasks() {
        const SPAWN_ITERS: u32 = 200;
        const SHUTDOWN_ITERS: u32 = 50;
        let per_call =
            |ns| super::budget_support::budget(Duration::from_nanos(ns)).as_nanos() as f64;
        let (spawn_budget_ns, shutdown_budget_ns) = (per_call(50_000), per_call(500_000));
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
            spawn_ns < spawn_budget_ns,
            "TaskRegistry::spawn exceeds {spawn_budget_ns} ns budget: {spawn_ns:.1} ns"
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
            shutdown_ns < shutdown_budget_ns,
            "TaskRegistry::shutdown exceeds {shutdown_budget_ns} ns/task budget: {shutdown_ns:.1} ns"
        );
    }

    #[test]
    fn task_registry_os_entry_stop_callback_and_scope_rule() {
        let registry = TaskRegistry::default();
        let stopped = Arc::new(AtomicBool::new(false));
        let observed = Arc::clone(&stopped);
        let _ = registry.spawn_os_thread("global-os", TaskScope::Global, || {});
        let fence = registry.open_account("a");
        assert!(
            registry
                .spawn_os_thread(
                    "scoped-without-stop",
                    TaskScope::account(fence.clone()),
                    || {}
                )
                .is_err(),
            "OS entry without a stop callback must be Global"
        );
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        registry
            .spawn_os_thread_with_stop(
                "stoppable-os",
                TaskScope::account(fence),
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

    #[tokio::test]
    async fn logout_late_spawn_rejected_not_global() {
        let registry = TaskRegistry::default();
        let _ = registry.open_account("acc");
        registry.switch_account(None, Some("acc")).await;
        let operation_scope = registry.active_scope();
        assert!(matches!(operation_scope, TaskScope::Account(_)));
        registry.switch_account(Some("acc"), None).await;
        assert_eq!(registry.active_scope(), TaskScope::Global);

        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let handle = registry.spawn("late-after-logout", operation_scope, async move {
            flag.store(true, Ordering::SeqCst);
        });
        let outcome = tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect("late spawn settles");
        assert!(
            outcome.is_err(),
            "late spawn for the logged-out account is rejected"
        );
        assert!(
            !ran.load(Ordering::SeqCst),
            "late spawn must not run as Global"
        );
        assert_eq!(registry.active_count(), 0);
    }

    #[tokio::test]
    async fn switch_back_new_account_spawn_accepted() {
        let registry = TaskRegistry::default();
        let _ = registry.open_account("a");
        let _ = registry.open_account("b");
        registry.switch_account(None, Some("a")).await;
        let _ = registry.open_account("b");
        // A -> B: transition synchronously before awaiting A's cancellation.
        let first = registry.transition_account(Some("a"), Some("b"));
        first.cancel_previous().await;
        // B -> A switch back: the new A fence is active before B's old tasks
        // are awaited, so a spawn for A is accepted immediately.
        let old_b_scope = registry.active_scope();
        let old_b = registry.spawn("old-b", old_b_scope, std::future::pending::<()>());
        let back = registry.transition_account(Some("b"), Some("a"));
        let scope_a = registry.active_scope();
        assert!(matches!(scope_a, TaskScope::Account(_)));
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let new_a = registry.spawn("new-a", scope_a, async move {
            flag.store(true, Ordering::SeqCst);
        });
        tokio::time::timeout(Duration::from_secs(1), new_a)
            .await
            .expect("new account spawn accepted immediately")
            .expect("new account task completes");
        assert!(ran.load(Ordering::SeqCst));
        assert_eq!(back.cancel_previous().await, 1);
        assert!(old_b.is_finished());
        assert!(registry.active_names().is_empty());
    }

    #[tokio::test]
    async fn stale_generation_after_reopen_rejected() {
        let registry = TaskRegistry::default();
        let old_fence = registry.open_account("acc");
        let old_scope = TaskScope::account(old_fence.clone());
        registry.close_account("acc").await;
        let reopened = registry.open_account("acc");
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let handle = registry.spawn("stale", old_scope, async move {
            flag.store(true, Ordering::SeqCst);
        });
        let outcome = tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect("stale spawn settles");
        assert!(outcome.is_err(), "stale generation spawn is rejected");
        assert!(!ran.load(Ordering::SeqCst));
        assert_eq!(reopened.generation(), old_fence.generation() + 1);
        let fresh = Arc::new(AtomicBool::new(false));
        let fresh_flag = Arc::clone(&fresh);
        registry
            .spawn("fresh", TaskScope::account(reopened), async move {
                fresh_flag.store(true, Ordering::SeqCst);
            })
            .await
            .expect("fresh generation spawn completes");
        assert!(fresh.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn close_and_open_race_does_not_cancel_new() {
        let registry = TaskRegistry::default();
        registry.switch_account(None, Some("a")).await;
        let old_dropped = Arc::new(AtomicBool::new(false));
        let old_flag = Arc::clone(&old_dropped);
        registry.spawn("old", registry.active_scope(), async move {
            struct Mark(Arc<AtomicBool>);
            impl Drop for Mark {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let _mark = Mark(old_flag);
            std::future::pending::<()>().await;
        });
        tokio::task::yield_now().await;
        // Transition marks A closed and takes the old entries synchronously;
        // reopening before the old cancellation is awaited must not cancel the
        // new generation's tasks.
        let close = registry.transition_account(Some("a"), None);
        let _reopen = registry.transition_account(None, Some("a"));
        let new_dropped = Arc::new(AtomicBool::new(false));
        let new_flag = Arc::clone(&new_dropped);
        let _new = registry.spawn("new", registry.active_scope(), async move {
            struct Mark(Arc<AtomicBool>);
            impl Drop for Mark {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let _mark = Mark(new_flag);
            std::future::pending::<()>().await;
        });
        tokio::task::yield_now().await;
        assert_eq!(close.cancel_previous().await, 1);
        assert!(old_dropped.load(Ordering::SeqCst));
        assert!(!new_dropped.load(Ordering::SeqCst));
        assert_eq!(
            registry.active_names(),
            vec!["new".to_owned()],
            "new-generation task survives the old close cancellation"
        );
        registry.shutdown().await;
        assert!(new_dropped.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn spawn_os_thread_with_stop_closed_account_fence() {
        let registry = TaskRegistry::default();
        let fence = registry.open_account("acc-os");
        let scope = TaskScope::account(fence.clone());
        registry.close_account("acc-os").await;
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let result = registry.spawn_os_thread_with_stop(
            "late-os",
            scope,
            || {},
            move || {
                flag.store(true, Ordering::SeqCst);
            },
        );
        assert!(result.is_err(), "closed account rejects OS entry");
        assert!(!ran.load(Ordering::SeqCst));

        let reopened = registry.open_account("acc-os");
        let stale =
            registry.spawn_os_thread_with_stop("stale-os", TaskScope::account(fence), || {}, || {});
        assert!(stale.is_err(), "stale generation rejects OS entry");
        registry
            .spawn_os_thread_with_stop("fresh-os", TaskScope::account(reopened), || {}, || {})
            .expect("fresh generation OS entry starts");
        registry.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_bounded_with_stuck_os_thread() {
        let registry = TaskRegistry::default();
        let stop_called = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop_called);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        registry
            .spawn_os_thread_with_stop(
                "stuck-os",
                TaskScope::Global,
                move || {
                    stop_flag.store(true, Ordering::SeqCst);
                },
                move || {
                    let _ = entered_tx.send(());
                    let _ = release_rx.recv();
                    let _ = done_tx.send(());
                },
            )
            .expect("stuck OS thread starts");
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("OS thread entered");
        let started = tokio::time::Instant::now();
        registry.shutdown().await;
        let elapsed = started.elapsed();
        assert!(stop_called.load(Ordering::SeqCst));
        assert!(
            elapsed >= Duration::from_millis(limits::SHUTDOWN_DEADLINE_MS),
            "shutdown waits until the global deadline: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_millis(limits::SHUTDOWN_DEADLINE_MS) + Duration::from_secs(1),
            "shutdown is bounded by the global deadline: {elapsed:?}"
        );
        release_tx.send(()).expect("release stuck thread");
        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("stuck OS thread was detached, not joined");
    }

    #[tokio::test(start_paused = true)]
    async fn stop_os_entry_detaches_thread_that_never_stops() {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let handle = std::thread::spawn(move || {
            let _ = entered_tx.send(());
            let _ = release_rx.recv();
        });
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("OS thread entered");
        let started = tokio::time::Instant::now();
        let deadline = started + Duration::from_millis(limits::SHUTDOWN_DEADLINE_MS);
        stop_os_entry(handle, deadline).await;
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(limits::SHUTDOWN_DEADLINE_MS) + Duration::from_secs(1),
            "stop_os_entry detaches at the deadline: {elapsed:?}"
        );
        release_tx.send(()).expect("release detached thread");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 12)]
    async fn shutdown_bounded_with_many_non_yielding_tasks() {
        const TASKS: usize = 10;
        const STALL: Duration = Duration::from_millis(150);
        struct Stall {
            delay: Duration,
            started: Arc<AtomicUsize>,
            announced: bool,
        }
        impl Future for Stall {
            type Output = ();
            fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
                if !self.announced {
                    self.announced = true;
                    self.started.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::sleep(self.delay);
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        }
        let registry = Arc::new(TaskRegistry::default());
        let started = Arc::new(AtomicUsize::new(0));
        for _ in 0..TASKS {
            registry.spawn(
                "non-yielding",
                TaskScope::Global,
                Stall {
                    delay: STALL,
                    started: Arc::clone(&started),
                    announced: false,
                },
            );
        }
        while started.load(Ordering::SeqCst) < TASKS {
            tokio::task::yield_now().await;
        }
        let began = tokio::time::Instant::now();
        registry.shutdown().await;
        let elapsed = began.elapsed();
        assert!(
            elapsed < STALL * 4,
            "entries are cancelled concurrently, not sequentially: {elapsed:?}"
        );
        assert_eq!(registry.active_count(), 0);
    }

    #[test]
    fn abort_fallback_when_cancel_not_cooperative() {
        struct Stubborn {
            dropped: Arc<AtomicBool>,
            started: Arc<AtomicBool>,
            shutdown_began: std::sync::mpsc::Receiver<()>,
            blocked_once: bool,
        }
        impl Future for Stubborn {
            type Output = ();
            fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
                if !self.blocked_once {
                    self.blocked_once = true;
                    self.started.store(true, Ordering::SeqCst);
                    // Blocks past the cancellation grace window, so the
                    // registry must fall back to aborting the task. The wait
                    // starts after the test took its start time: counting from
                    // `started` let a slow test thread use part of it up.
                    let _ = self.shutdown_began.recv();
                    std::thread::sleep(
                        Duration::from_millis(limits::CANCEL_GRACE_WAIT_MS)
                            + Duration::from_millis(120),
                    );
                }
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        }
        impl Drop for Stubborn {
            fn drop(&mut self) {
                self.dropped.store(true, Ordering::SeqCst);
            }
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test runtime");
        let registry = TaskRegistry::with_runtime(runtime.handle());
        let dropped = Arc::new(AtomicBool::new(false));
        let started = Arc::new(AtomicBool::new(false));
        let (begin_shutdown, shutdown_began) = std::sync::mpsc::channel();
        let handle = registry.spawn(
            "stubborn",
            TaskScope::Global,
            Stubborn {
                dropped: Arc::clone(&dropped),
                started: Arc::clone(&started),
                shutdown_began,
                blocked_once: false,
            },
        );
        runtime.block_on(async {
            while !started.load(Ordering::SeqCst) {
                tokio::task::yield_now().await;
            }
            let began = tokio::time::Instant::now();
            begin_shutdown.send(()).expect("stubborn task is waiting");
            registry.shutdown().await;
            let elapsed = began.elapsed();
            assert!(
                elapsed >= Duration::from_millis(limits::CANCEL_GRACE_WAIT_MS),
                "shutdown waited out the cancellation grace: {elapsed:?}"
            );
            assert!(
                elapsed < Duration::from_secs(1),
                "abort fallback stopped the task before the deadline: {elapsed:?}"
            );
        });
        assert!(dropped.load(Ordering::SeqCst));
        let outcome = runtime
            .block_on(async { tokio::time::timeout(Duration::from_secs(1), handle).await })
            .expect("aborted task settles");
        assert!(outcome.is_err(), "task was aborted by the registry");
    }
}

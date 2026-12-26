//! The one gate that every create of an upload goes through.
//!
//! It has two sides. The engine asks before a file leaves the queue (`admit`)
//! and says when its run is over (`end`); a closed gate holds no slot and no
//! worker. The provider takes a pass before every create (`pass`) and tells
//! what the server answered to every step (`report`).
//!
//! ```text
//! First (one file alone) --the file goes through--> Open
//!   ^                  \--refused / no network---> Closed
//!   |                                                 ^ |
//!   |            Open --refused / no network---------/  |
//!   +-------------------time is over / user goes on-----+
//! ```
//!
//! Nothing is stored: a new gate starts with `First`.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use mypikpak_domain::{error::DomainError, transfers::OperationId};
use tokio::sync::watch;

use crate::{
    limits::{
        UPLOAD_PACE_BROKEN_FILES, UPLOAD_PACE_CLOSED_MAX_MS, UPLOAD_PACE_CLOSED_MS,
        UPLOAD_PACE_DAILY_TEST_MS, UPLOAD_PACE_DISTANCE_MAX_MS, UPLOAD_PACE_DISTANCE_MIN_MS,
        UPLOAD_PACE_DISTANCE_MS, UPLOAD_PACE_NETWORK_FAILURES, UPLOAD_PACE_NETWORK_TEST_MS,
        UPLOAD_PACE_QUOTA_DISTANCE_MAX_MS, UPLOAD_PACE_QUOTA_FREE_PART,
        UPLOAD_PACE_RETRY_AFTER_MAX_MS, UPLOAD_PACE_SHRINK_FILES, UPLOAD_PACE_SLEEP_STEP_MS,
    },
    shared::sync::lock,
    transfers::{
        ports::{Clock, TransferFuture},
        views::{UploadPaceReason, UploadPaceState, UploadPaceView},
    },
};

/// Allows ONE create (LUP-B20). Only [`UploadPace::pass`] makes it, and the
/// function that sends takes it by value.
#[must_use = "a pass allows one create"]
pub struct UploadPass(());

/// What the server said to one step of an upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadAnswer {
    /// An answer that is none of the others.
    Answered,
    /// The object storage has taken bytes of the file.
    Stored,
    /// 429, 503 of the object storage, or a code that means too often.
    Slowed { retry_after_ms: Option<u64> },
    /// Drive full, monthly quota or daily number (SPC-B01).
    Quota(DomainError),
    /// The server failed by itself (5xx).
    Broken,
    /// No answer came.
    NoResponse,
}

impl UploadAnswer {
    /// The answer behind the error of a read that brings nothing else.
    // reuse-ignore: sorts a DomainError for the gate; quota_error turns a stored code into one
    pub fn of(error: DomainError) -> Self {
        match error {
            DomainError::NetworkFailed | DomainError::DriveTimeout => Self::NoResponse,
            DomainError::RateLimited => Self::Slowed {
                retry_after_ms: None,
            },
            DomainError::RateLimitedFor(ms) => Self::Slowed {
                retry_after_ms: Some(ms),
            },
            DomainError::DriveSpaceFull
            | DomainError::TrafficQuotaReached
            | DomainError::DailyTaskLimit => Self::Quota(error),
            _ => Self::Answered,
        }
    }
}

/// One quota as the headers of a create tell it (LUP-B21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UploadQuota {
    pub limit: u64,
    pub rest: u64,
    pub left_ms: u64,
}

#[derive(Clone, Copy)]
struct Stop {
    reason: UploadPaceReason,
    /// On the clock of the app. `None` waits for the user.
    until_ms: Option<u64>,
    /// The same time for the page. A cut network has none: each new test
    /// would only be a new event.
    resumes_at_ms: Option<u64>,
}

impl Stop {
    fn new(clock: &dyn Clock, reason: UploadPaceReason, wait_ms: Option<u64>) -> Self {
        Self {
            reason,
            until_ms: wait_ms.map(|wait| clock.now_ms().saturating_add(wait)),
            resumes_at_ms: wait_ms
                .filter(|_| reason != UploadPaceReason::Network)
                .map(|wait| clock.unix_ms().saturating_add(wait)),
        }
    }
}

enum Gate {
    /// ONE file goes alone; `after` is the closing it tests.
    First {
        file: Option<OperationId>,
        after: Option<Stop>,
    },
    Open,
    Closed(Stop),
}

/// A file between `admit` and `end`.
#[derive(Default)]
struct Run {
    /// The gate closed meanwhile: the file goes back to the queue.
    cut: bool,
    /// Paused or cancelled: no further pass.
    stopped: bool,
}

struct State {
    gate: Gate,
    runs: HashMap<OperationId, Run>,
    list_generation: u64,
    /// Refusals in a row.
    refusals: u32,
    /// The distance after a refusal, and the one of the quota headers.
    slowed_ms: u64,
    quota_ms: u64,
    good_files: u32,
    next_start_ms: u64,
    next_create_ms: u64,
    /// When the engine has to look again.
    wake_ms: Option<u64>,
    /// Failures of the network in a row, and the files they came from.
    lost: usize,
    lost_files: HashSet<OperationId>,
    /// Files the server answered with an error of its own since the last one
    /// that went through.
    broken_files: HashSet<OperationId>,
    /// How often a file has opened the gate.
    opened: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            gate: Gate::First {
                file: None,
                after: None,
            },
            runs: HashMap::new(),
            list_generation: 0,
            refusals: 0,
            slowed_ms: 0,
            quota_ms: 0,
            good_files: 0,
            next_start_ms: 0,
            next_create_ms: 0,
            wake_ms: None,
            lost: 0,
            lost_files: HashSet::new(),
            broken_files: HashSet::new(),
            opened: 0,
        }
    }
}

impl State {
    fn check_list(&self, generation: u64) -> Result<(), DomainError> {
        if self.list_generation != generation || matches!(self.gate, Gate::Closed(_)) {
            return Err(DomainError::Cancelled);
        }
        Ok(())
    }

    fn distance_ms(&self) -> u64 {
        self.slowed_ms.max(self.quota_ms)
    }

    /// A closing whose time is over lets one file go.
    fn expire(&mut self, now: u64, unix: u64) -> bool {
        let Gate::Closed(stop) = self.gate else {
            return false;
        };
        let due = stop.until_ms.is_some_and(|until| until <= now)
            || stop.resumes_at_ms.is_some_and(|resumes| resumes <= unix);
        if !due {
            return false;
        }
        self.wake_ms = None;
        self.gate = Gate::First {
            file: None,
            after: Some(stop),
        };
        true
    }

    fn is_cut(&self, file: &OperationId) -> bool {
        self.runs.get(file).is_some_and(|run| run.cut)
    }

    /// The first file went through.
    fn open(&mut self) -> bool {
        if !matches!(self.gate, Gate::First { .. }) {
            return false;
        }
        self.gate = Gate::Open;
        self.refusals = 0;
        self.opened = self.opened.wrapping_add(1);
        true
    }

    fn close(&mut self, stop: Stop) {
        self.list_generation = self.list_generation.wrapping_add(1);
        for run in self.runs.values_mut() {
            run.cut = true;
        }
        self.good_files = 0;
        self.lost = 0;
        self.lost_files.clear();
        self.broken_files.clear();
        self.wake_ms = stop.until_ms;
        self.gate = Gate::Closed(stop);
    }

    /// LUP-B22. `late`: the answer of a file that an earlier closing has cut.
    fn refuse(&mut self, clock: &dyn Clock, late: bool, retry_after_ms: Option<u64>) -> bool {
        let asked = retry_after_ms
            .filter(|wait| *wait > 0)
            .map(|wait| wait.min(UPLOAD_PACE_RETRY_AFTER_MAX_MS));
        if let Gate::Closed(closed) = self.gate {
            // Sent before the closing: no new refusal, but the server may ask
            // for more time than it did before.
            let longer = asked
                .map(|wait| Stop::new(clock, UploadPaceReason::Slowed, Some(wait)))
                .filter(|stop| {
                    closed.reason == UploadPaceReason::Slowed && stop.until_ms > closed.until_ms
                });
            let Some(stop) = longer else {
                return false;
            };
            self.close(stop);
            return true;
        }
        if late {
            return false;
        }
        // The test after a closing went alone, so the distance is not to blame.
        if !matches!(self.gate, Gate::First { after: Some(_), .. }) {
            self.slowed_ms = self
                .slowed_ms
                .saturating_mul(2)
                .clamp(UPLOAD_PACE_DISTANCE_MS, UPLOAD_PACE_DISTANCE_MAX_MS);
        }
        let wait = asked.unwrap_or_else(|| {
            2_u64
                .saturating_pow(self.refusals)
                .saturating_mul(UPLOAD_PACE_CLOSED_MS)
                .min(UPLOAD_PACE_CLOSED_MAX_MS)
        });
        self.refusals = self.refusals.saturating_add(1);
        self.close(Stop::new(clock, UploadPaceReason::Slowed, Some(wait)));
        true
    }

    /// LUP-B25.
    // reuse-ignore: closes the gate for a quota; quota_error only names the error of a code
    fn exhaust(&mut self, clock: &dyn Clock, error: DomainError) -> bool {
        let (reason, wait) = match error {
            DomainError::DriveSpaceFull => (UploadPaceReason::Space, None),
            DomainError::TrafficQuotaReached => (UploadPaceReason::Traffic, None),
            DomainError::DailyTaskLimit => {
                (UploadPaceReason::Daily, Some(UPLOAD_PACE_DAILY_TEST_MS))
            }
            _ => return false,
        };
        if matches!(self.gate, Gate::Closed(closed) if closed.reason == reason) {
            return false;
        }
        self.close(Stop::new(clock, reason, wait));
        true
    }

    /// LUP-B24: three failures in a row on different files, or on all files
    /// when fewer are running. One file that gets no answer six times in a row
    /// while no other gets one either is a cut as well. The test after a
    /// closing closes again at once.
    fn lose(&mut self, clock: &dyn Clock, file: &OperationId) -> bool {
        if matches!(self.gate, Gate::Closed(_)) {
            return false;
        }
        self.lost = self.lost.saturating_add(1);
        self.lost_files.insert(file.clone());
        let testing = matches!(self.gate, Gate::First { after: Some(_), .. });
        let files = UPLOAD_PACE_NETWORK_FAILURES.min(self.runs.len());
        let gone = (self.lost >= UPLOAD_PACE_NETWORK_FAILURES && self.lost_files.len() >= files)
            || self.lost >= 2 * UPLOAD_PACE_NETWORK_FAILURES;
        if !testing && !gone {
            return false;
        }
        self.close_network(clock);
        true
    }

    /// LUP-B29: a server in trouble is left alone like one that refuses. One
    /// file alone never closes the gate, the fault may be its own.
    fn stumble(&mut self, clock: &dyn Clock, file: &OperationId) -> bool {
        self.lost = 0;
        self.lost_files.clear();
        self.broken_files.insert(file.clone());
        self.broken_files.len() >= UPLOAD_PACE_BROKEN_FILES && self.refuse(clock, false, None)
    }

    fn close_network(&mut self, clock: &dyn Clock) {
        self.close(Stop::new(
            clock,
            UploadPaceReason::Network,
            Some(UPLOAD_PACE_NETWORK_TEST_MS),
        ));
    }

    fn count_good_file(&mut self) {
        self.good_files += 1;
        if self.good_files < UPLOAD_PACE_SHRINK_FILES {
            return;
        }
        self.good_files = 0;
        self.slowed_ms = self.slowed_ms * 3 / 4;
        if self.slowed_ms < UPLOAD_PACE_DISTANCE_MIN_MS {
            self.slowed_ms = 0;
        }
    }
}

/// The gate. One per engine; [`UploadPace::reset`] gives a new account a new
/// one (LUP-B28).
pub struct UploadPace {
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    /// Counts the changes that a wait or the engine has to know about.
    changes: watch::Sender<u64>,
    /// Only a provider without an engine (`unbound()`) accepts unknown files.
    unbound: bool,
}

impl UploadPace {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            state: Mutex::new(State::default()),
            changes: watch::Sender::new(0),
            unbound: false,
        }
    }

    /// The gate of a provider that no engine has bound yet.
    pub fn unbound() -> Self {
        Self {
            unbound: true,
            ..Self::new(Arc::new(
                RuntimeClock(crate::shared::clock::monotonic_now()),
            ))
        }
    }

    fn notify(&self) {
        self.changes
            .send_modify(|changes| *changes = changes.wrapping_add(1));
    }

    // --- the side of the engine ---

    /// May this file leave the queue? Only asked when a slot is free.
    pub fn admit(&self, file: &OperationId) -> bool {
        let now = self.clock.now_ms();
        let unix = self.clock.unix_ms();
        let mut guard = lock(&self.state);
        let state = &mut *guard;
        let expired = state.expire(now, unix);
        let distance = state.distance_ms();
        let ready_ms = state.next_start_ms.max(state.next_create_ms);
        let admitted = match &mut state.gate {
            Gate::Closed(_) => false,
            Gate::First { file: Some(_), .. } => false,
            Gate::First { file: first, .. } => {
                *first = Some(file.clone());
                true
            }
            // LUP-B27: a file whose create would only wait stays in the queue,
            // so that it takes no slot from a download.
            Gate::Open if now < ready_ms => {
                state.wake_ms = Some(ready_ms);
                false
            }
            Gate::Open => {
                state.next_start_ms = now.saturating_add(distance);
                true
            }
        };
        if admitted {
            state.runs.insert(file.clone(), Run::default());
        }
        drop(guard);
        if expired {
            self.notify();
        }
        admitted
    }

    /// The run of a file is over. `true` when the gate has ended it: the file
    /// goes back to the queue and uses no retry (LUP-B23/B24).
    pub fn end(&self, file: &OperationId, done: bool) -> bool {
        let mut guard = lock(&self.state);
        let state = &mut *guard;
        let Some(run) = state.runs.remove(file) else {
            return false;
        };
        let mut moved = false;
        if done && !run.cut {
            moved = state.open();
            state.broken_files.clear();
            state.count_good_file();
        } else if let Gate::First { file: first, .. } = &mut state.gate
            && first.as_ref() == Some(file)
        {
            *first = None;
            moved = true;
        }
        drop(guard);
        if moved {
            self.notify();
        }
        run.cut || run.stopped
    }

    /// Has the gate closed since this file started? Asked before each further
    /// try; the error ends the run.
    pub fn check(&self, file: &OperationId) -> Result<(), DomainError> {
        if lock(&self.state).is_cut(file) {
            return Err(DomainError::RateLimited);
        }
        Ok(())
    }

    pub fn check_read(&self, file: &OperationId) -> Result<(), DomainError> {
        let state = lock(&self.state);
        let run = state.runs.get(file);
        if run.map_or(!self.unbound, |run| run.stopped) {
            return Err(DomainError::Cancelled);
        }
        if run.is_some_and(|run| run.cut) || matches!(state.gate, Gate::Closed(_)) {
            return Err(DomainError::RateLimited);
        }
        Ok(())
    }

    pub fn list_generation(&self) -> u64 {
        lock(&self.state).list_generation
    }

    pub fn check_list(&self, generation: u64) -> Result<(), DomainError> {
        lock(&self.state).check_list(generation)
    }

    pub fn report_list(&self, generation: u64, answer: UploadAnswer) -> Result<bool, DomainError> {
        let mut state = lock(&self.state);
        state.check_list(generation)?;
        let moved = match answer {
            UploadAnswer::Slowed { retry_after_ms } => {
                state.refuse(self.clock.as_ref(), false, retry_after_ms)
            }
            UploadAnswer::Quota(error) => state.exhaust(self.clock.as_ref(), error),
            _ => false,
        };
        let may_send = state.check_list(generation).is_ok();
        drop(state);
        if moved {
            self.notify();
        }
        Ok(may_send)
    }

    /// LUP-B28: a paused or cancelled file gets no pass any more; a wait for
    /// one ends at once. What is already sent goes on.
    pub fn cancel(&self, file: &OperationId) {
        let mut guard = lock(&self.state);
        let Some(run) = guard.runs.get_mut(file) else {
            return;
        };
        run.stopped = true;
        drop(guard);
        self.notify();
    }

    /// 「继续」: one file goes at once. The time a server has asked for is
    /// kept.
    pub fn reopen(&self) {
        let mut guard = lock(&self.state);
        if !matches!(guard.gate, Gate::Closed(stop) if stop.reason != UploadPaceReason::Slowed) {
            return;
        }
        guard.wake_ms = None;
        guard.gate = Gate::First {
            file: None,
            after: None,
        };
        drop(guard);
        self.notify();
    }

    /// LUP-B28: a new account starts with a new gate.
    pub fn reset(&self) {
        let mut state = lock(&self.state);
        *state = State {
            list_generation: state.list_generation.wrapping_add(1),
            ..State::default()
        };
        drop(state);
        self.notify();
    }

    /// A list of a folder job failed, which belongs to no file. `true`: the
    /// gate closes and the job waits with it.
    pub(in crate::transfers) fn hold(&self, code: &str, retry_after_ms: Option<u64>) -> bool {
        if !crate::transfers::state::transient_upload_code(Some(code)) {
            return false;
        }
        let clock = self.clock.as_ref();
        let mut guard = lock(&self.state);
        if !matches!(guard.gate, Gate::Closed(_)) {
            if code == "rate_limited" {
                guard.refuse(clock, false, retry_after_ms);
            } else {
                guard.close_network(clock);
            }
            drop(guard);
            self.notify();
        }
        true
    }

    /// How often a file has opened the gate: two equal numbers mean that
    /// nothing went through in between.
    pub(in crate::transfers) fn opened(&self) -> u64 {
        lock(&self.state).opened
    }

    /// One file is on its way alone, and its answer decides.
    pub(in crate::transfers) fn testing(&self) -> bool {
        matches!(lock(&self.state).gate, Gate::First { file: Some(_), .. })
    }

    pub(in crate::transfers) fn closed(&self) -> bool {
        matches!(lock(&self.state).gate, Gate::Closed(_))
    }

    /// LUP-B25: why all jobs have to stop, as a reason of a job.
    pub(in crate::transfers) fn job_stop(&self) -> Option<&'static str> {
        let Gate::Closed(stop) = lock(&self.state).gate else {
            return None;
        };
        match stop.reason {
            UploadPaceReason::Space => Some("space"),
            UploadPaceReason::Traffic => Some("traffic"),
            UploadPaceReason::Daily => Some("daily"),
            UploadPaceReason::Slowed | UploadPaceReason::Network => None,
        }
    }

    /// LUP-B32: a test after a closing still shows that closing, so the line
    /// on the page does not come and go with each test.
    pub fn view(&self) -> UploadPaceView {
        let stop = match lock(&self.state).gate {
            Gate::Closed(stop) => Some(stop),
            Gate::First { after, .. } => after,
            Gate::Open => None,
        };
        stop.map_or_else(UploadPaceView::default, |stop| UploadPaceView {
            state: UploadPaceState::Closed,
            reason: Some(stop.reason),
            resumes_at_ms: stop.resumes_at_ms,
        })
    }

    pub(in crate::transfers) fn subscribe(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Ends when the gate has changed or its time has come. The engine drops
    /// and renews this wait at every command.
    pub(in crate::transfers) async fn moved(&self, changes: &mut watch::Receiver<u64>) {
        loop {
            let wake = {
                let now = self.clock.now_ms();
                let unix = self.clock.unix_ms();
                let mut state = lock(&self.state);
                if state.expire(now, unix) {
                    return;
                }
                if let Some(wake) = state.wake_ms
                    && now >= wake
                {
                    state.wake_ms = None;
                    return;
                }
                state.wake_ms
            };
            let Some(wake) = wake else {
                let _ = changes.changed().await;
                return;
            };
            if self.rest(changes, wake).await {
                return;
            }
        }
    }

    /// One part of a wait, never longer than the step: a computer that slept
    /// looks at the wall clock again. True when the gate has changed.
    async fn rest(&self, changes: &mut watch::Receiver<u64>, wake: u64) -> bool {
        let step = self
            .clock
            .now_ms()
            .saturating_add(UPLOAD_PACE_SLEEP_STEP_MS);
        tokio::select! {
            _ = changes.changed() => true,
            _ = self.clock.sleep_until(wake.min(step)) => false,
        }
    }

    // --- the side of the provider ---

    /// LUP-B20/B21: the pass for one create, after the distance to the last
    /// one. A closed gate gives none and nobody waits here for it to open.
    pub async fn pass(&self, file: &OperationId) -> Result<UploadPass, DomainError> {
        let mut changes = self.changes.subscribe();
        loop {
            changes.mark_unchanged();
            let (next, expired) = {
                let now = self.clock.now_ms();
                let unix = self.clock.unix_ms();
                let mut state = lock(&self.state);
                let run = state.runs.get(file);
                // Reject unknown, stopped, or cut files before mutating the gate.
                if run.map_or(!self.unbound, |run| run.stopped) {
                    return Err(DomainError::Cancelled);
                }
                if run.is_some_and(|run| run.cut) {
                    return Err(DomainError::RateLimited);
                }
                let expired = state.expire(now, unix);
                if matches!(state.gate, Gate::Closed(_)) {
                    (Err(DomainError::RateLimited), expired)
                } else if now >= state.next_create_ms {
                    state.next_create_ms = now.saturating_add(state.distance_ms());
                    (Ok(None), expired)
                } else {
                    (Ok(Some(state.next_create_ms)), expired)
                }
            };
            if expired {
                self.notify();
            }
            let Some(next) = next? else {
                return Ok(UploadPass(()));
            };
            self.rest(&mut changes, next).await;
        }
    }

    /// Every answer of an upload step, before it becomes a `DomainError`.
    pub fn report(&self, file: &OperationId, answer: UploadAnswer) {
        self.report_file(file, answer, false);
    }

    pub fn report_read(&self, file: &OperationId, answer: UploadAnswer) -> Result<(), DomainError> {
        if self.report_file(file, answer, true) {
            Ok(())
        } else {
            Err(DomainError::RateLimited)
        }
    }

    fn report_file(&self, file: &OperationId, answer: UploadAnswer, read: bool) -> bool {
        let clock = self.clock.as_ref();
        let mut guard = lock(&self.state);
        let run = guard.runs.get(file).map(|run| run.cut);
        if run.is_none() && !self.unbound {
            return false;
        }
        let cut = run == Some(true);
        if read && (cut || matches!(guard.gate, Gate::Closed(_))) {
            return false;
        }
        let moved = match answer {
            UploadAnswer::Answered | UploadAnswer::Stored | UploadAnswer::Broken if cut => false,
            UploadAnswer::Answered | UploadAnswer::Stored => {
                guard.lost = 0;
                guard.lost_files.clear();
                if answer == UploadAnswer::Stored {
                    guard.broken_files.clear();
                    guard.open()
                } else {
                    false
                }
            }
            UploadAnswer::Broken => run == Some(false) && guard.stumble(clock, file),
            UploadAnswer::Slowed { retry_after_ms } => guard.refuse(clock, cut, retry_after_ms),
            UploadAnswer::Quota(error) => guard.exhaust(clock, error),
            // Without a run there are no other files to compare with.
            UploadAnswer::NoResponse => run == Some(false) && guard.lose(clock, file),
        };
        drop(guard);
        if moved {
            self.notify();
        }
        true
    }

    /// LUP-B21: the rest of each window is spread over its time and one part
    /// in ten stays free. No headers, no distance.
    pub fn set_quotas(&self, quotas: &[UploadQuota]) {
        let distance = quotas
            .iter()
            .map(|quota| {
                let free = quota
                    .rest
                    .saturating_sub(quota.limit / UPLOAD_PACE_QUOTA_FREE_PART);
                quota.left_ms / free.max(1)
            })
            .max()
            .unwrap_or(0);
        lock(&self.state).quota_ms = distance.min(UPLOAD_PACE_QUOTA_DISTANCE_MAX_MS);
    }
}

struct RuntimeClock(tokio::time::Instant);

impl Clock for RuntimeClock {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    // reuse-ignore: the Clock port of a provider without an engine (tests, probe); the app clock lives in desktop
    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            crate::shared::retry::sleep_ms(deadline_ms.saturating_sub(self.now_ms())).await;
            Ok(())
        })
    }
}

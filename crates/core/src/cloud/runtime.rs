//! Shared polling runtime: state container, snapshot plumbing and helpers.

use std::collections::{HashMap, VecDeque};

use mypikpak_domain::{
    cloud::{CloudTaskState, TarTaskSnapshot, TarTaskState},
    settings::{NotificationKind, TerminalEvent, TerminalSource},
};
use tokio::sync::mpsc;

pub use crate::limits::MAX_CLOUD_TERMINAL_BASELINE;

use crate::cloud::subscription::CloudSnapshotQueue;
use crate::cloud::views::{CloudEvent, CloudSnapshot, CloudTaskView};

pub(in crate::cloud) struct Runtime {
    pub(in crate::cloud) session_id: String,
    pub(in crate::cloud) epoch: u64,
    pub(in crate::cloud) generation: u64,
    pub(in crate::cloud) revision: u64,
    pub(in crate::cloud) polling: bool,
    pub(in crate::cloud) unavailable: bool,
    pub(in crate::cloud) active: Vec<CloudTaskView>,
    pub(in crate::cloud) unresolved: Vec<CloudTaskView>,
    pub(in crate::cloud) finished: Vec<CloudTaskView>,
    pub(in crate::cloud) transferred_bytes: u64,
    pub(in crate::cloud) total_bytes: u64,
    pub(in crate::cloud) tar_tasks: Vec<TarTaskSnapshot>,
    pub(in crate::cloud) subscribers: Vec<CloudSnapshotQueue>,
    pub(in crate::cloud) loop_running: bool,
    pub(in crate::cloud) next_tick_ms: u64,
}

impl Runtime {
    pub(in crate::cloud) fn new(session_id: String, epoch: u64, generation: u64) -> Self {
        Self {
            session_id,
            epoch,
            generation,
            revision: 0,
            polling: true,
            unavailable: false,
            active: Vec::new(),
            unresolved: Vec::new(),
            finished: Vec::new(),
            transferred_bytes: 0,
            total_bytes: 0,
            tar_tasks: Vec::new(),
            subscribers: Vec::new(),
            loop_running: false,
            next_tick_ms: 0,
        }
    }

    pub(in crate::cloud) fn snapshot(&self) -> CloudSnapshot {
        let (completed_count, failed_count) =
            self.finished
                .iter()
                .fold((0, 0), |(completed, failed), task| match task.state {
                    CloudTaskState::Completed => (completed + 1, failed),
                    CloudTaskState::Failed => (completed, failed + 1),
                    _ => (completed, failed),
                });
        CloudSnapshot {
            session_id: self.session_id.clone(),
            revision: self.revision,
            polling: self.polling,
            unavailable: self.unavailable,
            active: self.active.clone(),
            unresolved: self.unresolved.clone(),
            finished: self.finished.clone(),
            completed_count,
            failed_count,
            transferred_bytes: self.transferred_bytes,
            total_bytes: self.total_bytes,
            tar_tasks: self.tar_tasks.clone(),
        }
    }

    pub(in crate::cloud) fn has_non_terminal(&self) -> bool {
        !self.active.is_empty()
            || !self.unresolved.is_empty()
            || self.unavailable
            || self
                .tar_tasks
                .iter()
                .any(|task| matches!(task.state, TarTaskState::Pending | TarTaskState::Running))
    }
}

#[derive(Default)]
pub(in crate::cloud) struct TerminalStateRing {
    map: HashMap<String, NotificationKind>,
    order: VecDeque<String>,
}

impl TerminalStateRing {
    fn get(&self, task_id: &str) -> Option<&NotificationKind> {
        self.map.get(task_id)
    }

    fn insert(&mut self, task_id: String, kind: NotificationKind) {
        match self.map.entry(task_id) {
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                entry.insert(kind);
            }
            std::collections::hash_map::Entry::Vacant(entry) => {
                if self.order.len() >= MAX_CLOUD_TERMINAL_BASELINE
                    && let Some(oldest) = self.order.pop_front()
                {
                    let key = entry.key().clone();
                    self.order.push_back(key);
                    entry.insert(kind);
                    self.map.remove(&oldest);
                } else {
                    self.order.push_back(entry.key().clone());
                    entry.insert(kind);
                }
            }
        }
    }

    pub(in crate::cloud) fn remove(&mut self, task_id: &str) {
        if self.map.remove(task_id).is_some() {
            self.order.retain(|id| id != task_id);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.map.len()
    }
}

pub(in crate::cloud) struct Inner {
    pub(in crate::cloud) runtime: Option<Runtime>,
    pub(in crate::cloud) next_generation: u64,
    pub(in crate::cloud) terminal_revision: u64,
    pub(in crate::cloud) terminal_baseline: VecDeque<TerminalEvent>,
    pub(in crate::cloud) terminal_subscribers: Vec<mpsc::UnboundedSender<TerminalEvent>>,
    pub(in crate::cloud) last_notified_terminal: TerminalStateRing,
    /// LC-30 (a): deduplicates the archive-folder refresh once an operation
    /// settles `Completed`.
    pub(in crate::cloud) completed_extract_refreshes: VecDeque<(String, String)>,
    /// PERF-F09: while false the polling loop makes no requests. An app
    /// process starts foregrounded, so the default is active; a session swap
    /// must not silently re-activate a backgrounded window.
    pub(in crate::cloud) window_active: bool,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            runtime: None,
            next_generation: 0,
            terminal_revision: 0,
            terminal_baseline: VecDeque::new(),
            terminal_subscribers: Vec::new(),
            last_notified_terminal: TerminalStateRing::default(),
            completed_extract_refreshes: VecDeque::new(),
            window_active: true,
        }
    }
}

pub(in crate::cloud) struct Collected {
    pub(in crate::cloud) active: Vec<CloudTaskView>,
    pub(in crate::cloud) unresolved: Vec<CloudTaskView>,
    pub(in crate::cloud) finished: Vec<CloudTaskView>,
    pub(in crate::cloud) tar_tasks: Vec<TarTaskSnapshot>,
    pub(in crate::cloud) newly_terminal: Vec<(String, NotificationKind)>,
}

pub(in crate::cloud) fn emit_terminal(inner: &mut Inner, task_id: String, kind: NotificationKind) {
    if inner.last_notified_terminal.get(&task_id) == Some(&kind) {
        return;
    }
    inner.last_notified_terminal.insert(task_id.clone(), kind);
    inner.terminal_revision += 1;
    let event = TerminalEvent {
        task_id,
        kind,
        files_done: u32::from(kind == NotificationKind::TaskCompleted),
        files_failed: u32::from(kind == NotificationKind::TaskFailed),
        revision: inner.terminal_revision,
        source: TerminalSource::Cloud,
    };
    if inner.terminal_baseline.len() >= MAX_CLOUD_TERMINAL_BASELINE {
        inner.terminal_baseline.pop_front();
    }
    inner.terminal_baseline.push_back(event.clone());
    crate::shared::terminal::publish(&mut inner.terminal_subscribers, &event);
}

pub(in crate::cloud) fn runtime_locked<'a>(
    inner: &'a mut Inner,
    expected: &str,
    epoch: u64,
) -> &'a mut Runtime {
    let replace = inner
        .runtime
        .as_ref()
        .is_none_or(|runtime| runtime.session_id != expected || runtime.epoch != epoch);
    if replace {
        inner.next_generation += 1;
        let generation = inner.next_generation;
        inner.runtime = Some(Runtime::new(expected.to_string(), epoch, generation));
    }
    let generation = inner.next_generation;
    inner
        .runtime
        .get_or_insert_with(|| Runtime::new(expected.to_string(), epoch, generation))
}

pub(in crate::cloud) fn session_runtime<'a>(
    inner: &'a mut Inner,
    expected: &str,
) -> Option<&'a mut Runtime> {
    inner
        .runtime
        .as_mut()
        .filter(|runtime| runtime.session_id == expected)
}

/// LC-38: the one place that raises the revision, so a publication without a
/// new revision is impossible.
pub(in crate::cloud) fn emit_snapshot(runtime: &mut Runtime) {
    runtime.revision += 1;
    let snapshot = runtime.snapshot();
    runtime
        .subscribers
        .retain(|subscriber| subscriber.enqueue_snapshot(CloudEvent::Snapshot(snapshot.clone())));
}

#[cfg(test)]
mod terminal_tests {
    use super::*;

    #[test]
    fn r11_only_pending_and_running_tar_tasks_keep_polling_alive() {
        use mypikpak_domain::transfers::OperationId;

        let mut runtime = Runtime::new("session".into(), 0, 0);
        assert!(!runtime.has_non_terminal());
        for (state, should_poll) in [
            (TarTaskState::Pending, true),
            (TarTaskState::Running, true),
            (TarTaskState::OutcomeUnknown, false),
            (TarTaskState::Confirmed, false),
            (TarTaskState::Failed, false),
        ] {
            runtime.tar_tasks = vec![TarTaskSnapshot {
                operation_id: OperationId("tar-op".into()),
                state,
                file_name: None,
                origin_label: None,
                error_code: None,
            }];
            assert_eq!(runtime.has_non_terminal(), should_poll, "{state:?}");
        }
    }

    #[test]
    fn cloud_terminal_emits_only_on_state_transition_and_caps_baseline() {
        let mut inner = Inner::default();
        let (tx, mut rx) = mpsc::unbounded_channel();
        inner.terminal_subscribers.push(tx);

        emit_terminal(&mut inner, "task-1".into(), NotificationKind::TaskCompleted);
        emit_terminal(&mut inner, "task-1".into(), NotificationKind::TaskCompleted);
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err());

        // Simulates retry returning task to active/unresolved before failing.
        inner.last_notified_terminal.remove("task-1");
        emit_terminal(&mut inner, "task-1".into(), NotificationKind::TaskFailed);
        assert_eq!(rx.try_recv().unwrap().kind, NotificationKind::TaskFailed);

        for i in 0..(MAX_CLOUD_TERMINAL_BASELINE + 5) {
            emit_terminal(
                &mut inner,
                format!("cap-{i}"),
                NotificationKind::TaskCompleted,
            );
        }
        assert_eq!(inner.terminal_baseline.len(), MAX_CLOUD_TERMINAL_BASELINE);
        assert_eq!(
            inner.last_notified_terminal.len(),
            MAX_CLOUD_TERMINAL_BASELINE
        );
    }
}

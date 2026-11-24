//! Shared polling runtime: state container, snapshot plumbing and helpers.

use mypikpak_domain::cloud::{TarTaskSnapshot, TarTaskState};
use tokio::sync::mpsc;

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
    pub(in crate::cloud) completed_count: u32,
    pub(in crate::cloud) failed_count: u32,
    pub(in crate::cloud) transferred_bytes: u64,
    pub(in crate::cloud) total_bytes: u64,
    pub(in crate::cloud) tar_tasks: Vec<TarTaskSnapshot>,
    pub(in crate::cloud) subscribers: Vec<mpsc::Sender<CloudEvent>>,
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
            completed_count: 0,
            failed_count: 0,
            transferred_bytes: 0,
            total_bytes: 0,
            tar_tasks: Vec::new(),
            subscribers: Vec::new(),
            loop_running: false,
            next_tick_ms: 0,
        }
    }

    pub(in crate::cloud) fn snapshot(&self) -> CloudSnapshot {
        CloudSnapshot {
            session_id: self.session_id.clone(),
            revision: self.revision,
            polling: self.polling,
            unavailable: self.unavailable,
            active: self.active.clone(),
            unresolved: self.unresolved.clone(),
            completed_count: self.completed_count,
            failed_count: self.failed_count,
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
                .any(|task| !matches!(task.state, TarTaskState::Confirmed | TarTaskState::Failed))
    }
}

#[derive(Default)]
pub(in crate::cloud) struct Inner {
    pub(in crate::cloud) runtime: Option<Runtime>,
    pub(in crate::cloud) next_generation: u64,
}

pub(in crate::cloud) struct Collected {
    pub(in crate::cloud) active: Vec<CloudTaskView>,
    pub(in crate::cloud) unresolved: Vec<CloudTaskView>,
    pub(in crate::cloud) resolved_completed: u32,
    pub(in crate::cloud) resolved_failed: u32,
    pub(in crate::cloud) tar_tasks: Vec<TarTaskSnapshot>,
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
    inner.runtime.as_mut().unwrap()
}

pub(in crate::cloud) fn send_snapshot(runtime: &mut Runtime, snapshot: CloudSnapshot) {
    runtime.subscribers.retain(|sender| {
        match sender.try_send(CloudEvent::Snapshot(snapshot.clone())) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => true,
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    });
}

pub(in crate::cloud) fn emit_snapshot(runtime: &mut Runtime) {
    let snapshot = runtime.snapshot();
    send_snapshot(runtime, snapshot);
}

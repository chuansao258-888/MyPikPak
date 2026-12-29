use std::collections::{HashMap, HashSet, VecDeque};

use mypikpak_domain::transfers::TransferId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransferKind {
    Download,
    Upload,
}

/// FIFO admission queue with independent budgets for each direction.
#[derive(Default)]
pub struct Scheduler {
    queue: VecDeque<(TransferId, TransferKind)>,
    queued: HashSet<TransferId>,
    active: HashMap<TransferId, TransferKind>,
    counts: [usize; 2],
    limits: [usize; 2],
}

impl TransferKind {
    fn index(self) -> usize {
        match self {
            Self::Download => 0,
            Self::Upload => 1,
        }
    }
}

impl Scheduler {
    pub fn new(max_active: usize) -> Self {
        Self {
            limits: [max_active; 2],
            ..Self::default()
        }
    }

    pub fn enqueue(&mut self, id: TransferId) {
        self.enqueue_kind(id, TransferKind::Download);
    }

    pub fn enqueue_kind(&mut self, id: TransferId, kind: TransferKind) {
        if self.queued.insert(id.clone()) {
            self.queue.push_back((id, kind));
        }
    }

    pub fn remove_queued(&mut self, id: &TransferId) -> bool {
        if !self.queued.remove(id) {
            return false;
        }
        self.queue.retain(|(queued, _)| queued != id);
        true
    }

    pub fn take_next(&mut self) -> Option<TransferId> {
        self.take_next_where(|_| true)
    }

    pub fn take_next_where(
        &mut self,
        mut may_start: impl FnMut(&TransferId) -> bool,
    ) -> Option<TransferId> {
        let at = self.queue.iter().position(|(id, kind)| {
            self.counts[kind.index()] < self.limits[kind.index()]
                && !self.active.contains_key(id)
                && may_start(id)
        })?;
        let (id, kind) = self.queue.remove(at)?;
        self.queued.remove(&id);
        self.active.insert(id.clone(), kind);
        self.counts[kind.index()] += 1;
        Some(id)
    }

    pub fn release_slot(&mut self, id: &TransferId) {
        if let Some(kind) = self.active.remove(id) {
            self.counts[kind.index()] -= 1;
        }
    }

    pub fn set_max_active(&mut self, kind: TransferKind, max_active: usize) {
        self.limits[kind.index()] = max_active;
    }

    pub fn clear(&mut self) {
        self.queue.clear();
        self.queued.clear();
        self.active.clear();
        self.counts = [0; 2];
    }

    pub fn active_count(&self) -> usize {
        self.active.len()
    }
    pub fn queued_count(&self) -> usize {
        self.queue.len()
    }
}

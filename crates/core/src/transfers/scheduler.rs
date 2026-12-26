use std::collections::VecDeque;

use mypikpak_domain::transfers::TransferId;

/// FIFO admission queue with a fixed active-slot budget (`running + pausing`).
#[derive(Default)]
pub struct Scheduler {
    queue: VecDeque<TransferId>,
    active: usize,
    max_active: usize,
}

impl Scheduler {
    pub fn new(max_active: usize) -> Self {
        Self {
            queue: VecDeque::new(),
            active: 0,
            max_active,
        }
    }

    pub fn enqueue(&mut self, id: TransferId) {
        if !self.queue.contains(&id) {
            self.queue.push_back(id);
        }
    }

    pub fn remove_queued(&mut self, id: &TransferId) -> bool {
        let before = self.queue.len();
        self.queue.retain(|queued| queued != id);
        before != self.queue.len()
    }

    pub fn take_next(&mut self) -> Option<TransferId> {
        self.take_next_where(|_| true)
    }

    /// The first entry that may start now; the ones before it keep their
    /// places (LUP-B27). `may_start` is only asked while a slot is free.
    pub fn take_next_where(
        &mut self,
        may_start: impl FnMut(&TransferId) -> bool,
    ) -> Option<TransferId> {
        if self.active >= self.max_active {
            return None;
        }
        let at = self.queue.iter().position(may_start)?;
        let next = self.queue.remove(at)?;
        self.active += 1;
        Some(next)
    }

    pub fn release_slot(&mut self) {
        self.active = self.active.saturating_sub(1);
    }

    pub fn set_max_active(&mut self, max_active: usize) {
        self.max_active = max_active;
    }

    pub fn active_count(&self) -> usize {
        self.active
    }

    pub fn queued_count(&self) -> usize {
        self.queue.len()
    }
}

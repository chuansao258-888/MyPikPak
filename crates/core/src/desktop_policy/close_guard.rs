#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseDecision {
    Allow,
    Request { generation: u64, attempt: u64 },
    Pending { generation: u64, attempt: u64 },
}

pub struct CloseGuard {
    generation: u64,
    pending: Option<u64>,
    acked: bool,
    timer_attempt: u64,
    permitted: bool,
    ui_available: bool,
}

impl Default for CloseGuard {
    fn default() -> Self {
        Self {
            generation: 0,
            pending: None,
            acked: false,
            timer_attempt: 0,
            permitted: false,
            ui_available: true,
        }
    }
}

impl CloseGuard {
    pub fn request(&mut self, active_local: usize) -> CloseDecision {
        if self.permitted {
            self.permitted = false;
            self.pending = None;
            self.acked = false;
            self.ui_available = true;
            return CloseDecision::Allow;
        }
        if active_local == 0 {
            self.pending = None;
            self.acked = false;
            self.ui_available = true;
            return CloseDecision::Allow;
        }
        if !self.ui_available {
            // One-shot protection: if the allowed close did not happen, restore normal guarding.
            self.ui_available = true;
            self.pending = None;
            self.acked = false;
            return CloseDecision::Allow;
        }
        if let Some(generation) = self.pending {
            self.acked = false;
            self.timer_attempt += 1;
            return CloseDecision::Pending {
                generation,
                attempt: self.timer_attempt,
            };
        }
        self.generation += 1;
        self.pending = Some(self.generation);
        self.acked = false;
        self.timer_attempt += 1;
        CloseDecision::Request {
            generation: self.generation,
            attempt: self.timer_attempt,
        }
    }

    pub fn acknowledge(&mut self, generation: u64) -> bool {
        if self.pending == Some(generation) {
            self.acked = true;
            self.ui_available = true;
            true
        } else {
            false
        }
    }

    pub fn confirm(&mut self, generation: u64) -> bool {
        if self.pending == Some(generation) {
            self.pending = None;
            self.acked = false;
            self.permitted = true;
            true
        } else {
            false
        }
    }

    pub fn revoke_permit(&mut self) {
        self.permitted = false;
    }

    pub fn cancel(&mut self, generation: u64) -> bool {
        if self.pending == Some(generation) {
            self.pending = None;
            self.acked = false;
            true
        } else {
            false
        }
    }

    pub fn mark_ui_unavailable(&mut self, generation: u64, attempt: u64) -> bool {
        if self.pending == Some(generation) && self.timer_attempt == attempt && !self.acked {
            self.pending = None;
            self.acked = false;
            self.ui_available = false;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_table_allows_when_zero_active_and_requests_when_nonzero() {
        let mut guard = CloseGuard::default();
        assert_eq!(guard.request(0), CloseDecision::Allow);
        assert_eq!(
            guard.request(3),
            CloseDecision::Request {
                generation: 1,
                attempt: 1,
            }
        );
    }

    #[test]
    fn reuses_generation_and_permission_is_one_shot_and_revocable() {
        let mut guard = CloseGuard::default();
        assert_eq!(
            guard.request(2),
            CloseDecision::Request {
                generation: 1,
                attempt: 1,
            }
        );
        assert_eq!(
            guard.request(2),
            CloseDecision::Pending {
                generation: 1,
                attempt: 2,
            }
        );
        assert!(guard.confirm(1));
        assert!(!guard.confirm(1));
        guard.revoke_permit();
        assert_eq!(
            guard.request(2),
            CloseDecision::Request {
                generation: 2,
                attempt: 3,
            }
        );
        assert!(guard.confirm(2));
        assert_eq!(guard.request(2), CloseDecision::Allow);
        assert_eq!(
            guard.request(2),
            CloseDecision::Request {
                generation: 3,
                attempt: 4,
            }
        );
    }

    #[test]
    fn pending_rearms_ack_timer_with_newest_attempt_and_unavailable_is_one_shot() {
        let mut guard = CloseGuard::default();
        assert_eq!(
            guard.request(1),
            CloseDecision::Request {
                generation: 1,
                attempt: 1,
            }
        );
        assert!(guard.acknowledge(1));
        assert!(!guard.mark_ui_unavailable(1, 1));

        // WebView reloads/crashes after ack: next close re-arms attempt 2 and resets acked.
        assert_eq!(
            guard.request(1),
            CloseDecision::Pending {
                generation: 1,
                attempt: 2,
            }
        );
        // Stale timer attempt 1 cannot mark unavailable.
        assert!(!guard.mark_ui_unavailable(1, 1));
        // Newest timer attempt 2 marks unavailable.
        assert!(guard.mark_ui_unavailable(1, 2));

        // Next request is allowed once, then normal behavior is restored if window stayed open.
        assert_eq!(guard.request(1), CloseDecision::Allow);
        assert_eq!(
            guard.request(1),
            CloseDecision::Request {
                generation: 2,
                attempt: 3,
            }
        );
    }

    #[test]
    fn active_dropping_to_zero_clears_pending_and_allows_close() {
        let mut guard = CloseGuard::default();
        assert_eq!(
            guard.request(2),
            CloseDecision::Request {
                generation: 1,
                attempt: 1,
            }
        );
        assert_eq!(guard.request(0), CloseDecision::Allow);
        assert!(!guard.confirm(1));
        assert_eq!(
            guard.request(1),
            CloseDecision::Request {
                generation: 2,
                attempt: 2,
            }
        );
    }
}

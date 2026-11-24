use super::state::AppState;

impl AppState {
    pub fn evaluate_close_guard(
        &self,
        active_local: usize,
    ) -> mypikpak_core::desktop_policy::CloseDecision {
        self.close_guard.lock().unwrap().request(active_local)
    }

    pub fn ack_close_request(&self, generation: u64) -> bool {
        self.close_guard.lock().unwrap().acknowledge(generation)
    }

    pub fn confirm_close_request(&self, generation: u64) -> bool {
        self.close_guard.lock().unwrap().confirm(generation)
    }

    pub fn revoke_close_permit(&self) {
        self.close_guard.lock().unwrap().revoke_permit();
    }

    pub fn cancel_close_request(&self, generation: u64) -> bool {
        self.close_guard.lock().unwrap().cancel(generation)
    }

    pub fn mark_close_ui_unavailable(&self, generation: u64, attempt: u64) -> bool {
        self.close_guard
            .lock()
            .unwrap()
            .mark_ui_unavailable(generation, attempt)
    }
}

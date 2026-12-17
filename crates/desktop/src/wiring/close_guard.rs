use mypikpak_core::sync::lock;
use super::state::AppState;

impl AppState {
    pub fn evaluate_close_guard(
        &self,
        active_local: usize,
    ) -> mypikpak_core::desktop_policy::CloseDecision {
        lock(&self.close_guard).request(active_local)
    }

    pub fn ack_close_request(&self, generation: u64) -> bool {
        lock(&self.close_guard).acknowledge(generation)
    }

    pub fn confirm_close_request(&self, generation: u64) -> bool {
        lock(&self.close_guard).confirm(generation)
    }

    pub fn revoke_close_permit(&self) {
        lock(&self.close_guard).revoke_permit();
    }

    pub fn cancel_close_request(&self, generation: u64) -> bool {
        lock(&self.close_guard).cancel(generation)
    }

    pub fn mark_close_ui_unavailable(&self, generation: u64, attempt: u64) -> bool {
        lock(&self.close_guard)
            .mark_ui_unavailable(generation, attempt)
    }
}

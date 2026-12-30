use crate::playback::session::{SessionRecord, SubtitleOrigin};

use super::SubtitleCandidate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::playback) enum CandidatesUpdate {
    Applied,
    Unchanged,
    Stale,
}

impl SessionRecord {
    pub(in crate::playback) fn claim_subtitle_user_choice(&self) -> u64 {
        let mut core = crate::shared::sync::lock(&self.core);
        core.subtitle_origin = SubtitleOrigin::User;
        core.subtitle_selection_gen = core.subtitle_selection_gen.wrapping_add(1);
        core.subtitle_selection_gen
    }

    pub(in crate::playback) fn subtitle_auto_fence(&self) -> (u64, SubtitleOrigin) {
        let core = crate::shared::sync::lock(&self.core);
        (core.subtitle_selection_gen, core.subtitle_origin)
    }

    pub(in crate::playback) fn subtitle_auto_rank(&self) -> Option<u8> {
        crate::shared::sync::lock(&self.core).subtitle_auto_rank
    }

    pub(in crate::playback) fn next_subtitle_candidates_gen(&self) -> u64 {
        let mut core = crate::shared::sync::lock(&self.core);
        core.subtitle_candidates_gen = core.subtitle_candidates_gen.wrapping_add(1);
        core.subtitle_candidates_gen
    }

    pub(in crate::playback) fn apply_subtitle_candidates(
        &self,
        candidates_gen: u64,
        candidates: Vec<SubtitleCandidate>,
    ) -> CandidatesUpdate {
        let mut core = crate::shared::sync::lock(&self.core);
        if candidates_gen <= core.subtitle_candidates_applied {
            return CandidatesUpdate::Stale;
        }
        core.subtitle_candidates_applied = candidates_gen;
        if core.subtitle_candidates == candidates {
            return CandidatesUpdate::Unchanged;
        }
        core.subtitle_candidates = candidates;
        CandidatesUpdate::Applied
    }

    pub(in crate::playback) fn subtitle_candidates(&self) -> Vec<SubtitleCandidate> {
        crate::shared::sync::lock(&self.core)
            .subtitle_candidates
            .clone()
    }

    pub(in crate::playback) fn set_subtitle_candidate_notice(&self, key: String, notice: String) {
        crate::shared::sync::lock(&self.core)
            .subtitle_candidate_notices
            .insert(key, notice);
    }

    pub(in crate::playback) fn set_subtitle_selected_candidate(&self, key: Option<String>) {
        crate::shared::sync::lock(&self.core).subtitle_selected_candidate = key;
    }

    pub(in crate::playback) fn take_switched_subtitle(&self) -> Option<String> {
        crate::shared::sync::lock(&self.core)
            .switched_subtitle
            .take()
    }

    pub(in crate::playback) fn abort_subtitle_auto(&self) {
        if let Some((_, task)) = crate::shared::sync::lock(&self.subtitle_auto_task).take() {
            task.abort();
        }
    }
}

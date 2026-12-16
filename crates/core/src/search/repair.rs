use mypikpak_domain::session::AccountScope;

use super::{FULL_REBUILD_AFTER_MS, SearchService, ports::IndexPatch, ports::is_known_epoch_ms};

impl SearchService {
    /// L4 self-repair: removes a missing entry from the active generation (and
    /// records the deletion for any in-flight build) when opening a search hit
    /// or folder fails with `DriveNotFound`.
    pub fn repair_missing_entry(&self, account: &AccountScope, entry_id: &str) {
        self.apply_changes(account, vec![IndexPatch::Delete(entry_id.to_owned())]);
    }

    /// L4 freshness check: triggers a background full rebuild when the active
    /// generation's `last_full_build_at_ms` is unknown (missing or legacy
    /// non-epoch `< 10^12` when the clock is epoch) or older than
    /// `FULL_REBUILD_AFTER_MS` (3 days).
    pub(super) fn should_full_rebuild(&self, last_full_build_at_ms: Option<i64>) -> bool {
        let now = self.clock.now_ms();
        match last_full_build_at_ms {
            None => is_known_epoch_ms(now),
            Some(built_at) => {
                (is_known_epoch_ms(now) && !is_known_epoch_ms(built_at))
                    || now.saturating_sub(built_at) > FULL_REBUILD_AFTER_MS
            }
        }
    }
}

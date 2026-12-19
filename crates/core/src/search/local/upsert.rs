use std::sync::Arc;

use mypikpak_domain::{
    drive::{DriveEntry, EntryId},
    error::DomainError,
};

use crate::search::{
    SearchService,
    local::rows::{indexed_from_drive_entry, rename_entry_patch},
    ports::{IndexPatch, PatchOutcome},
};

impl SearchService {
    /// FB-03: upserts one newly created drive entry onto the local index on the
    /// foreground writer lane (STU-B04) before the IPC command returns, reusing
    /// [`SearchService::apply_changes_with_sync`] + `IndexPatch::Upsert`.
    // reuse-ignore: session-scoped foreground index write wrapper over apply_changes_with_sync; create_folder performs the remote drive mutation
    pub fn upsert_local_entry_for_session(
        self: &Arc<Self>,
        expected_session_id: &str,
        parent_id: Option<&EntryId>,
        entry: &DriveEntry,
    ) -> Result<PatchOutcome, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let patch = IndexPatch::Upsert(indexed_from_drive_entry(entry, parent_id));
        let outcome = self.apply_changes_with_sync(&account, vec![patch], None)?;
        self.mark_dirty_and_trigger_l3(&account);
        Ok(outcome)
    }

    /// FB-03: renames one indexed entry on the foreground writer lane before
    /// the IPC command returns, reusing [`SearchService::apply_changes_with_sync`]
    /// + `IndexPatch::Rename`.
    // reuse-ignore: session-scoped foreground index rename wrapper over apply_changes_with_sync; rename_entry calls the remote provider
    pub fn rename_local_entry_for_session(
        self: &Arc<Self>,
        expected_session_id: &str,
        entry: &DriveEntry,
    ) -> Result<PatchOutcome, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let patch = rename_entry_patch(entry);
        let outcome = self.apply_changes_with_sync(&account, vec![patch], None)?;
        self.mark_dirty_and_trigger_l3(&account);
        Ok(outcome)
    }
}

//! TRF-U06 / UPL-FIX I-07: after an upload settles `Completed`, reconcile the
//! target folder so the open listing gains the new row without a full reload.
//!
//! One responsibility: the completion-side folder refresh. Coalesced per
//! `(account, parent)` with a 300 ms window, at most one run per key (later
//! completions during a run mark it dirty for exactly one more run), cooldown
//! cleared and the CURRENT scope epoch read (never bumped, UPL-PR-5), so the
//! observer never supersedes the user's own reconcile.

use std::{collections::HashMap, sync::Arc};

use mypikpak_domain::{
    drive::{DriveListQuery, EntryId},
    session::AccountScope,
};

use crate::{drive::DriveRemote, search::SearchService, transfers::UploadCompletionObserver};

use super::{folder_reconcile, reconcile_scope::ScopeEpochs, write_through::ObservedDriveRemote};

/// TRF-U06: completions for one folder within this window share one reconcile.
use crate::limits::UPLOAD_REFRESH_COALESCE_MS;
/// Registry bound: the oldest idle keys are dropped first beyond this.
use crate::limits::UPLOAD_REFRESH_KEYS_MAX;

type RefreshKey = (AccountScope, Option<String>);

struct RefreshEntry {
    seq: u64,
    running: bool,
    dirty: bool,
}

#[derive(Default)]
pub(super) struct UploadRefreshRegistry {
    entries: HashMap<RefreshKey, RefreshEntry>,
    seq: u64,
}

impl UploadCompletionObserver for ObservedDriveRemote {
    /// Never blocks: records the coalescing state and hands the work to a
    /// spawned task (session checks and the crawl are awaited there).
    fn upload_completed(&self, account: &AccountScope, target_folder: Option<&EntryId>) {
        let key: RefreshKey = (account.clone(), target_folder.map(|id| id.0.clone()));
        let mut registry = crate::shared::sync::lock(&self.upload_refresh);
        if let Some(entry) = registry.entries.get_mut(&key) {
            // A window is already armed (or a run owns the key): a completion
            // during a run marks it dirty for exactly one more run.
            if entry.running {
                entry.dirty = true;
            }
            return;
        }
        if registry.entries.len() >= UPLOAD_REFRESH_KEYS_MAX {
            let victim = registry
                .entries
                .iter()
                .filter(|(_, entry)| !entry.running)
                .min_by_key(|(_, entry)| entry.seq)
                .map(|(key, _)| key.clone());
            if let Some(victim) = victim {
                registry.entries.remove(&victim);
            }
        }
        registry.seq = registry.seq.wrapping_add(1);
        let seq = registry.seq;
        registry.entries.insert(
            key.clone(),
            RefreshEntry {
                seq,
                running: false,
                dirty: false,
            },
        );
        drop(registry);

        let inner = Arc::clone(&self.inner);
        let search = Arc::clone(&self.search);
        let scope_epochs = Arc::clone(&self.scope_epochs);
        let registry = Arc::clone(&self.upload_refresh);
        self.search.tasks.spawn(
            "search.upload-refresh",
            crate::shared::tasks::TaskScope::Global,
            async move {
                search.sleep_ms(UPLOAD_REFRESH_COALESCE_MS).await;
                loop {
                    {
                        let mut registry = crate::shared::sync::lock(&registry);
                        match registry.entries.get_mut(&key) {
                            Some(entry) if entry.seq == seq => entry.running = true,
                            // Evicted while the window was open: superseded.
                            _ => return,
                        }
                    }
                    let dead_session =
                        refresh_folder(&inner, &search, &scope_epochs, &key.0, key.1.as_deref())
                            .await;
                    let mut registry = crate::shared::sync::lock(&registry);
                    match registry.entries.get_mut(&key) {
                        Some(entry) if entry.seq == seq => {
                            entry.running = false;
                            if dead_session || !entry.dirty {
                                registry.entries.remove(&key);
                                return;
                            }
                            entry.dirty = false;
                        }
                        _ => return,
                    }
                }
            },
        );
    }
}

/// Returns `true` when the session behind this refresh is gone, which ends the
/// key's coalescing entirely.
async fn refresh_folder(
    inner: &Arc<dyn DriveRemote>,
    search: &Arc<SearchService>,
    scope_epochs: &Arc<ScopeEpochs>,
    account: &AccountScope,
    parent: Option<&str>,
) -> bool {
    if search.current_session_for(account).await.is_none() {
        search.diag_line("upload_refresh outcome=dead_session");
        return true;
    }
    crate::shared::sync::lock(&search.state)
        .reconcile_cooldowns
        .remove(&(account.clone(), parent.map(str::to_owned)));
    let Some(epoch) = scope_epochs.current(account, parent) else {
        // The folder was never opened through the observed remote in this
        // process: there is no live listing to gain the new row.
        search.diag_line("upload_refresh outcome=no_scope");
        return false;
    };
    let query = DriveListQuery {
        parent_id: parent.map(|id| EntryId(id.to_owned())),
        ..Default::default()
    };
    // The commit publishes the DriveChange through `reconcile_folder`; a
    // superseded or failed crawl leaves the open listing untouched.
    if folder_reconcile::crawl_and_reconcile(inner, search, scope_epochs, account, &query, epoch)
        .await
        .is_err()
    {
        search.diag_line("upload_refresh outcome=error");
    }
    false
}

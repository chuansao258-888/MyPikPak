//! TRF-U06 / UPL-FIX I-07: after an upload settles `Completed`, reconcile the
//! target folder so the open listing gains the new row without a full reload.
//! LC-5: a tar pack changes entries in place on the server and gives their
//! parent folders the same refresh.
//!
//! One responsibility: the completion-side folder refresh. Coalesced per
//! `(account, parent)` with a 300 ms window, at most one run per key (later
//! completions during a run mark it dirty for exactly one more run), cooldown
//! cleared and the CURRENT scope epoch read (never bumped, UPL-PR-5), so the
//! observer never supersedes the user's own reconcile.

use std::{
    collections::{BTreeSet, HashMap},
    future::Future,
    pin::Pin,
    sync::Arc,
};

use mypikpak_domain::{
    drive::{DriveListQuery, EntryId},
    error::DomainError,
    session::AccountScope,
};

use crate::{
    drive::DriveRemote,
    search::{
        SearchService,
        local::folder::{ReconcileCommit, ReconcileFence},
    },
    transfers::{ListingStamp, UploadCompletionObserver, UploadTargetListing},
};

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
    /// LC-5: also re-list a folder no page ever opened, because a facet page
    /// shows its entries from the index.
    unopened_too: bool,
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
        self.schedule_refresh(account, target_folder, false);
    }

    fn upload_job_ended(&self, account: &AccountScope, target_folder: Option<&EntryId>) {
        self.schedule_refresh(account, target_folder, true);
    }

    fn listing_started(&self, account: &AccountScope) -> Option<ListingStamp> {
        Some(ListingStamp {
            fence: crate::shared::sync::lock(&self.search.state).reconcile_fence_of(account),
            opened: self.scope_epochs.latest(),
        })
    }

    // reuse-ignore: writes one folder list into the index; settlements observes finished uploads
    fn folder_listed<'a>(
        &'a self,
        account: &'a AccountScope,
        listing: &'a UploadTargetListing,
        stamp: ListingStamp,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            match self.commit_listing(account, listing, stamp).await {
                Ok(ReconcileCommit::Committed) => {}
                Ok(ReconcileCommit::MutationStale | ReconcileCommit::NotApplied) => {
                    self.schedule_refresh(account, listing.folder.as_ref(), true);
                }
                Err(_) => self.search.diag_line("upload_listing outcome=error"),
            }
        })
    }
}

impl ObservedDriveRemote {
    /// LIB-B68: a page that opened the folder after `stamp` has the newer list.
    // reuse-ignore: writes a list that is already here; crawl_and_reconcile asks the server for one
    async fn commit_listing(
        &self,
        account: &AccountScope,
        listing: &UploadTargetListing,
        stamp: ListingStamp,
    ) -> Result<ReconcileCommit, DomainError> {
        let folder = listing.folder.as_ref();
        let parent = folder.map(|id| id.0.as_str());
        // The listing makes no scope: the folders of one job would push the
        // scopes of open pages out.
        let _gate = match self.scope_epochs.current(account, parent) {
            Some(_) => Some(self.scope_epochs.acquire(account, parent).await),
            None => None,
        };
        if self
            .scope_epochs
            .current(account, parent)
            .is_some_and(|epoch| epoch > stamp.opened)
        {
            return Ok(ReconcileCommit::MutationStale);
        }
        let fence = ReconcileFence {
            before: stamp.fence,
            background: self.scope_epochs.opened(account, parent).is_none(),
        };
        self.search
            .reconcile_folder(account, folder, &listing.entries, fence)
            .await
    }

    /// LIB-B68: reads one folder to its end into the index, opened by a page or
    /// not; the caller waits for it. `Ok` means that the list was written.
    // reuse-ignore: session entry of the organize port; the crawl itself is crawl_and_reconcile
    pub async fn read_folder(
        &self,
        expected_session_id: &str,
        folder: &EntryId,
    ) -> Result<(), DomainError> {
        let account = self
            .search
            .with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let epoch = self
            .scope_epochs
            .current_or_initialize(&account, Some(&folder.0))
            .await;
        let query = DriveListQuery {
            parent_id: Some(folder.clone()),
            ..Default::default()
        };
        folder_reconcile::crawl_and_reconcile(
            &self.inner,
            &self.search,
            &self.scope_epochs,
            &account,
            &query,
            epoch,
            true,
        )
        .await
        .map(|_| ())
    }

    /// LC-5: the server converted `entry_ids` in place (same id, now a `.tar`
    /// file) or may have. Each parent folder is refreshed once. `origin` is the
    /// folder they were picked in; `None` is the root or a facet page, so the
    /// index names the parents. An entry it does not know has no parent to
    /// re-list and is left to the incremental sync.
    pub async fn entries_converted(
        &self,
        account: &AccountScope,
        origin: Option<&EntryId>,
        entry_ids: &[EntryId],
    ) {
        if origin.is_some() {
            self.schedule_refresh(account, origin, true);
            return;
        }
        let ids: BTreeSet<String> = entry_ids.iter().map(|id| id.0.clone()).collect();
        let wanted = ids.len();
        let search = Arc::clone(&self.search);
        let scope = account.clone();
        let rows = crate::shared::store_call::store_call(move || {
            let ids: Vec<String> = ids.into_iter().collect();
            search.store_ref()?.entries_by_ids(&scope, &ids)
        })
        .await
        .unwrap_or_default();
        let need_l3 = rows.len() < wanted;
        let parents: BTreeSet<Option<String>> = rows.into_iter().map(|row| row.parent_id).collect();
        if need_l3 || parents.len() > UPLOAD_REFRESH_KEYS_MAX {
            self.search.mark_dirty_and_trigger_l3(account);
        }
        if parents.len() > UPLOAD_REFRESH_KEYS_MAX {
            return;
        }
        for parent in parents {
            self.schedule_refresh(account, parent.map(EntryId).as_ref(), true);
        }
    }

    // reuse-ignore: arms the refresh window of one folder; mark_dirty_and_trigger_l3 is the fallback it calls when no window is free
    fn schedule_refresh(
        &self,
        account: &AccountScope,
        folder: Option<&EntryId>,
        unopened_too: bool,
    ) {
        let key: RefreshKey = (account.clone(), folder.map(|id| id.0.clone()));
        let mut evicted_account = None;
        let mut overflow = false;
        let seq = {
            let mut registry = crate::shared::sync::lock(&self.upload_refresh);
            if let Some(entry) = registry.entries.get_mut(&key) {
                entry.unopened_too |= unopened_too;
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
                    evicted_account = Some(victim.0);
                } else {
                    overflow = true;
                }
            }
            if overflow {
                0
            } else {
                registry.seq = registry.seq.wrapping_add(1);
                let seq = registry.seq;
                registry.entries.insert(
                    key.clone(),
                    RefreshEntry {
                        seq,
                        running: false,
                        dirty: false,
                        unopened_too,
                    },
                );
                seq
            }
        };
        if let Some(evicted) = evicted_account {
            self.search.mark_dirty_and_trigger_l3(&evicted);
        }
        if overflow {
            self.search.mark_dirty_and_trigger_l3(account);
            return;
        }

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
                    let unopened_too = {
                        let mut registry = crate::shared::sync::lock(&registry);
                        match registry.entries.get_mut(&key) {
                            Some(entry) if entry.seq == seq => {
                                entry.running = true;
                                // A single upload during this run asks for less.
                                std::mem::take(&mut entry.unopened_too)
                            }
                            // Evicted while the window was open: superseded.
                            _ => return,
                        }
                    };
                    let dead_session = refresh_folder(
                        &inner,
                        &search,
                        &scope_epochs,
                        &key.0,
                        key.1.as_deref(),
                        unopened_too,
                    )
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
    unopened_too: bool,
) -> bool {
    if search.current_session_for(account).await.is_none() {
        search.diag_line("upload_refresh outcome=dead_session");
        return true;
    }
    crate::shared::sync::lock(&search.state)
        .reconcile_cooldowns
        .remove(&(account.clone(), parent.map(str::to_owned)));
    let epoch = if unopened_too {
        scope_epochs.current_or_initialize(account, parent).await
    } else if let Some(epoch) = scope_epochs.opened(account, parent) {
        epoch
    } else {
        // No page opened the folder through the observed remote in this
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
    if folder_reconcile::crawl_and_reconcile(
        inner,
        search,
        scope_epochs,
        account,
        &query,
        epoch,
        unopened_too,
    )
    .await
    .is_err()
    {
        search.diag_line("upload_refresh outcome=error");
    }
    false
}

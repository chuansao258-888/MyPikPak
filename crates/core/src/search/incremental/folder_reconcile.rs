//! BRW-B03a / BRW-B05a / BRW-B19: the authoritative `lr1:` folder reconcile.
//!
//! The reconcile is the only crawl allowed to delete local children, so it runs
//! against the complete unfiltered folder listing, re-checks its scope epoch
//! after every page, and commits under the same guard that made the final
//! check. A commit discarded by an unrelated mutation is retried (BRW-B19a);
//! a scope-epoch supersession still returns at once.

use std::{collections::HashSet, sync::Arc};

use mypikpak_domain::{
    drive::{DriveEntry, DriveListQuery, DrivePage, EntryId, FilterCategory},
    drive_sort::sort_entries,
    error::DomainError,
    session::AccountScope,
};

use crate::{
    drive::DriveRemote,
    search::{SearchService, local::folder::ReconcileCommit, local::rows::filter_entries},
};
use tokio::sync::Mutex;

use super::reconcile_scope::ScopeEpochs;

/// BRW-B19a: the initial crawl plus at most two retries.
const MAX_ATTEMPTS: u32 = 3;

/// GAP-BRW-2: a failing local read surfaces as an error (the UI keeps the
/// open list and offers retry) instead of an empty page that wipes it.
fn local_rows(
    search: &SearchService,
    account: &AccountScope,
    query: &DriveListQuery,
) -> Result<Vec<DriveEntry>, DomainError> {
    search
        .local_folder(account, query)
        .map(|(_, _, items)| items)
}

/// A superseded crawl never reconciles: `reconcile_folder` marks the parent
/// covered and deletes the children it did not see. The UI replaces the list
/// with an `lr1:` answer, so a superseded crawl re-serves the folder's current
/// local rows — an empty page here would visibly wipe an open folder.
fn superseded_page(
    search: &SearchService,
    account: &AccountScope,
    query: &DriveListQuery,
) -> Result<DrivePage, DomainError> {
    Ok(DrivePage {
        items: local_rows(search, account, query)?,
        next_cursor: None,
    })
}

/// BRW-B19b: one redacted debug line per reconcile attempt.
#[allow(clippy::too_many_arguments)]
fn log_reconcile(
    search: &SearchService,
    parent: Option<&str>,
    pages: usize,
    rows: usize,
    attempt: u32,
    outcome: &str,
    started_ms: i64,
) {
    search.diag_line(format!(
        "reconcile parent={} pages={pages} rows={rows} attempt={attempt} outcome={outcome} elapsed_ms={}",
        if parent.is_none() { "root" } else { "folder" },
        search.monotonic_ms().saturating_sub(started_ms),
    ));
}

async fn epoch_is_current(
    scope_epochs: &Mutex<ScopeEpochs>,
    account: &AccountScope,
    parent: Option<&str>,
    epoch: u64,
) -> bool {
    scope_epochs.lock().await.is_current(account, parent, epoch)
}

enum CommitOutcome {
    Committed,
    /// The user reopened the folder (scope epoch moved): never retried.
    SupersededScope,
    /// An unrelated mutation bumped `mutation_epoch` (or the patch did not
    /// land): the crawl data is fine, the commit may be retried.
    Discarded,
}

/// BRW-B05a: the last currency check and the write share one `scope_epochs`
/// guard, so a page-1 reopen of the same folder either supersedes this reconcile
/// outright or waits for it. Sync by construction: a std guard never spans an
/// await.
async fn commit_if_current(
    search: &SearchService,
    scope_epochs: &Mutex<ScopeEpochs>,
    account: &AccountScope,
    parent_id: Option<&EntryId>,
    epoch: u64,
    items: &[DriveEntry],
    mutation_epoch: u64,
) -> Result<CommitOutcome, DomainError> {
    let parent = parent_id.map(|id| id.0.as_str());
    let lock_started = search.monotonic_ms();
    let guard = scope_epochs.lock().await;
    search.diag_line(format!(
        "reconcile stage=commit_lock parent={} wait_ms={}",
        if parent.is_none() { "root" } else { "folder" },
        search.monotonic_ms().saturating_sub(lock_started),
    ));
    if !guard.is_current(account, parent, epoch) {
        return Ok(CommitOutcome::SupersededScope);
    }
    let commit_started = search.monotonic_ms();
    let committed = match search
        .reconcile_folder(account, parent_id, items, mutation_epoch)
        .await?
    {
        ReconcileCommit::Committed => CommitOutcome::Committed,
        // BRW-B19a: only a scope bump counts as supersession; every
        // `reconcile_folder` decline (an unrelated mutation, or a patch that
        // did not land on the active generation) is retryable.
        ReconcileCommit::MutationStale | ReconcileCommit::NotApplied => CommitOutcome::Discarded,
    };
    search.diag_line(format!(
        "reconcile stage=commit_done parent={} ms={}",
        if parent.is_none() { "root" } else { "folder" },
        search.monotonic_ms().saturating_sub(commit_started),
    ));
    drop(guard);
    Ok(committed)
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn crawl_and_reconcile(
    inner: &Arc<dyn DriveRemote>,
    search: &SearchService,
    scope_epochs: &Mutex<ScopeEpochs>,
    account: &AccountScope,
    query: &DriveListQuery,
    epoch: u64,
) -> Result<DrivePage, DomainError> {
    let parent = query.parent_id.as_ref().map(|id| id.0.as_str());
    let started_ms = search.monotonic_ms();
    let mut items: Vec<DriveEntry> = Vec::new();
    // BRW-B19a: a commit discarded by an unrelated mutation re-crawls the
    // whole folder with a fresh `mutation_epoch` snapshot, up to 2 retries.
    for attempt in 1..=MAX_ATTEMPTS {
        let mutation_epoch = search.state.lock().unwrap().mutation_epoch;
        let mut request = query.clone();
        request.cursor = None;
        // BRW-B03a: a provider-side category filter would make every non-matching
        // child look deleted, so the reconcile request is always the whole folder.
        request.filter_category = FilterCategory::All;
        let mut crawled = Vec::new();
        let mut seen = HashSet::new();
        let mut pages = 0usize;
        let mut superseded = false;
        loop {
            if !epoch_is_current(scope_epochs, account, parent, epoch).await {
                superseded = true;
                break;
            }
            let page = match inner.list_directory_reconcile(account, &request).await {
                Ok(page) => page,
                Err(error) => {
                    log_reconcile(
                        search,
                        parent,
                        pages,
                        crawled.len(),
                        attempt,
                        &format!("error:{error:?}"),
                        started_ms,
                    );
                    return Err(error);
                }
            };
            pages += 1;
            crawled.extend(page.items);
            // BRW-B05a: currency is checked after every page response, before the
            // continuation cursor is inspected, so the final page cannot slip a
            // stale write past a page-1 reopen of the same folder.
            if !epoch_is_current(scope_epochs, account, parent, epoch).await {
                superseded = true;
                break;
            }
            let Some(next) = page.next_cursor else {
                break;
            };
            if !seen.insert(next.clone()) {
                log_reconcile(
                    search,
                    parent,
                    pages,
                    crawled.len(),
                    attempt,
                    &format!("error:{:?}", DomainError::DriveInvalidResponse),
                    started_ms,
                );
                return Err(DomainError::DriveInvalidResponse);
            }
            request.cursor = Some(next);
        }
        if superseded {
            log_reconcile(
                search,
                parent,
                pages,
                crawled.len(),
                attempt,
                "superseded_scope",
                started_ms,
            );
            return superseded_page(search, account, query);
        }
        match commit_if_current(
            search,
            scope_epochs,
            account,
            query.parent_id.as_ref(),
            epoch,
            &crawled,
            mutation_epoch,
        )
        .await?
        {
            CommitOutcome::Committed => {
                log_reconcile(
                    search,
                    parent,
                    pages,
                    crawled.len(),
                    attempt,
                    "committed",
                    started_ms,
                );
                items = crawled;
                break;
            }
            CommitOutcome::SupersededScope => {
                log_reconcile(
                    search,
                    parent,
                    pages,
                    crawled.len(),
                    attempt,
                    "superseded_scope",
                    started_ms,
                );
                return superseded_page(search, account, query);
            }
            CommitOutcome::Discarded => {
                log_reconcile(
                    search,
                    parent,
                    pages,
                    crawled.len(),
                    attempt,
                    "discarded_mutation",
                    started_ms,
                );
                if attempt == MAX_ATTEMPTS {
                    // Give up: the local rows are returned as before BRW-B19a.
                    return superseded_page(search, account, query);
                }
            }
        }
    }
    let mut page_items = items;
    // The caller's filter/sort only shapes the returned page (BRW-B03a).
    filter_entries(&mut page_items, query.filter_category);
    sort_entries(
        &mut page_items,
        query.sort_field,
        query.sort_direction,
        query.folders_first,
    );
    Ok(DrivePage {
        items: page_items,
        next_cursor: None,
    })
}

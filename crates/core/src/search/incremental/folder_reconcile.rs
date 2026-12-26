//! BRW-B03a / BRW-B05a / BRW-B19: the authoritative `lr1:` folder reconcile.
//!
//! The reconcile is the only crawl allowed to delete local children, so it runs
//! against the complete unfiltered folder listing, re-checks its scope epoch
//! after every page, and commits under the same guard that made the final
//! check. A commit discarded by a parent-less mutation or another folder's
//! structural reconcile commit is retried (BRW-B19a/d); a scope-epoch
//! supersession still returns at once.

use std::{collections::HashSet, sync::Arc};

use mypikpak_domain::{
    drive::{DriveEntry, DriveListQuery, DrivePage, EntryId, FilterCategory},
    drive_sort::sort_entries,
    error::DomainError,
    session::AccountScope,
};

use crate::{
    drive::DriveRemote,
    search::{
        SearchService,
        local::{
            folder::{ReconcileCommit, ReconcileFence},
            rows::filter_entries,
        },
    },
};

use super::reconcile_scope::ScopeEpochs;

/// BRW-B19a: the initial crawl plus at most two retries.
use crate::limits::FOLDER_RECONCILE_MAX_ATTEMPTS as MAX_ATTEMPTS;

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

enum CommitOutcome {
    Committed,
    /// The user reopened the folder (scope epoch moved): never retried.
    SupersededScope,
    /// The reconcile fence moved during the crawl — a parent-less mutation or
    /// another folder's structural reconcile commit (BRW-B19d) — or the patch
    /// did not land: the crawl data is fine, the commit may be retried.
    Discarded,
}

/// BRW-B05a / AUD-R05: the last currency check and the write share one
/// per-scope `(account, parent)` gate, so a page-1 reopen of the same folder
/// either supersedes this reconcile outright or waits for it — while a reopen of
/// any other folder takes a different gate and never waits behind this folder's
/// storage I/O. The gate is held from the final check through `reconcile_folder`'s
/// `mark_folder_coverage`, exactly serializing reopen-bump against this commit.
async fn commit_if_current(
    search: &SearchService,
    scope_epochs: &Arc<ScopeEpochs>,
    account: &AccountScope,
    parent_id: Option<&EntryId>,
    epoch: u64,
    items: &[DriveEntry],
    fence: ReconcileFence,
) -> Result<CommitOutcome, DomainError> {
    let parent = parent_id.map(|id| id.0.as_str());
    let lock_started = search.monotonic_ms();
    let guard = scope_epochs.acquire(account, parent).await;
    search.diag_line(format!(
        "reconcile stage=commit_lock parent={} wait_ms={}",
        if parent.is_none() { "root" } else { "folder" },
        search.monotonic_ms().saturating_sub(lock_started),
    ));
    if !scope_epochs.guard_is_current(&guard, epoch) {
        return Ok(CommitOutcome::SupersededScope);
    }
    // LIB-B68: under the gate no page can open the folder before the commit.
    let fence = ReconcileFence {
        background: fence.background && scope_epochs.opened(account, parent).is_none(),
        ..fence
    };
    let commit_started = search.monotonic_ms();
    let committed = match search
        .reconcile_folder(account, parent_id, items, fence)
        .await?
    {
        ReconcileCommit::Committed => CommitOutcome::Committed,
        // BRW-B19a/d: only a scope bump counts as supersession; every
        // `reconcile_folder` decline (a parent-less mutation or a structural
        // commit elsewhere during the crawl, or a patch that did not land on
        // the active generation) is retryable.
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
    scope_epochs: &Arc<ScopeEpochs>,
    account: &AccountScope,
    query: &DriveListQuery,
    epoch: u64,
    background: bool,
) -> Result<DrivePage, DomainError> {
    enum ReconcileError {
        Discarded,
        Fatal(DomainError),
    }

    enum ReconcileAttempt {
        Committed(Vec<DriveEntry>),
        Superseded,
    }

    let parent = query.parent_id.as_ref().map(|id| id.0.as_str());
    let started_ms = search.monotonic_ms();
    let _slot = background.then(|| scope_epochs.pin(account, parent));
    // BRW-B19a/d: a commit discarded by a parent-less mutation or another
    // folder's structural commit re-crawls the whole folder with a fresh
    // reconcile-fence snapshot, up to 2 retries.
    let retry_policy = mypikpak_domain::retry::RetryPolicy {
        max_attempts: MAX_ATTEMPTS,
        initial_delay_ms: 0,
        max_delay_ms: 0,
        multiplier_x10: 10,
        jitter: false,
        honor_retry_after: false,
    };
    struct ReconcileRetryState<'a> {
        inner: &'a Arc<dyn DriveRemote>,
        search: &'a SearchService,
        scope_epochs: &'a Arc<ScopeEpochs>,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
        epoch: u64,
        parent: Option<&'a str>,
        started_ms: i64,
        background: bool,
        attempt: u32,
    }

    let mut retry_state = ReconcileRetryState {
        inner,
        search,
        scope_epochs,
        account,
        query,
        epoch,
        parent,
        started_ms,
        background,
        attempt: 0,
    };
    let result = crate::shared::retry::run_retry(
        &retry_policy,
        false,
        &crate::shared::retry::TokioSleeper,
        &mut retry_state,
        |state: &mut ReconcileRetryState<'_>| {
            Box::pin(async move {
                state.attempt = state.attempt.saturating_add(1);
                let attempt = state.attempt;
                let current_attempt = attempt;
                let inner = state.inner;
                let search = state.search;
                let scope_epochs = state.scope_epochs;
                let account = state.account;
                let query = state.query;
                let epoch = state.epoch;
                let parent = state.parent;
                let started_ms = state.started_ms;
                let fence = ReconcileFence {
                    before: crate::shared::sync::lock(&search.state).reconcile_fence_of(account),
                    background: state.background,
                };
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
                    if !scope_epochs.is_current(account, parent, epoch) {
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
                                current_attempt,
                                &format!("error:{error:?}"),
                                started_ms,
                            );
                            return Err(ReconcileError::Fatal(error));
                        }
                    };
                    pages += 1;
                    crawled.extend(page.items);
                    // BRW-B05a: currency is checked after every page response, before the
                    // continuation cursor is inspected, so the final page cannot slip a
                    // stale write past a page-1 reopen of the same folder.
                    if !scope_epochs.is_current(account, parent, epoch) {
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
                            current_attempt,
                            &format!("error:{:?}", DomainError::DriveInvalidResponse),
                            started_ms,
                        );
                        return Err(ReconcileError::Fatal(DomainError::DriveInvalidResponse));
                    }
                    request.cursor = Some(next);
                }
                if superseded {
                    log_reconcile(
                        search,
                        parent,
                        pages,
                        crawled.len(),
                        current_attempt,
                        "superseded_scope",
                        started_ms,
                    );
                    return Ok(ReconcileAttempt::Superseded);
                }
                let commit = commit_if_current(
                    search,
                    scope_epochs,
                    account,
                    query.parent_id.as_ref(),
                    epoch,
                    &crawled,
                    fence,
                )
                .await
                .map_err(ReconcileError::Fatal)?;
                match commit {
                    CommitOutcome::Committed => {
                        log_reconcile(
                            search,
                            parent,
                            pages,
                            crawled.len(),
                            current_attempt,
                            "committed",
                            started_ms,
                        );
                        Ok(ReconcileAttempt::Committed(crawled))
                    }
                    CommitOutcome::SupersededScope => {
                        log_reconcile(
                            search,
                            parent,
                            pages,
                            crawled.len(),
                            current_attempt,
                            "superseded_scope",
                            started_ms,
                        );
                        Ok(ReconcileAttempt::Superseded)
                    }
                    CommitOutcome::Discarded => {
                        log_reconcile(
                            search,
                            parent,
                            pages,
                            crawled.len(),
                            current_attempt,
                            "discarded_mutation",
                            started_ms,
                        );
                        Err(ReconcileError::Discarded)
                    }
                }
            })
        },
        |error| match error {
            ReconcileError::Discarded => mypikpak_domain::http::HttpClass::Retryable {
                retry_after_ms: None,
            },
            ReconcileError::Fatal(_) => mypikpak_domain::http::HttpClass::InvalidInput,
        },
    )
    .await;
    let mut page_items = match result {
        Ok(ReconcileAttempt::Committed(items)) => items,
        Ok(ReconcileAttempt::Superseded) | Err(ReconcileError::Discarded) => {
            // LIB-B68: nobody shows the rows of a background read, but its
            // caller has to know that nothing was written.
            if background {
                return Err(DomainError::RequestConflict);
            }
            // Give up: the local rows are returned as before BRW-B19a.
            return superseded_page(search, account, query);
        }
        Err(ReconcileError::Fatal(error)) => return Err(error),
    };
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

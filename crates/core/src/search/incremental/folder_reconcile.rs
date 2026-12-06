//! BRW-B03a / BRW-B05a: the authoritative `lr1:` folder reconcile.
//!
//! The reconcile is the only crawl allowed to delete local children, so it runs
//! against the complete unfiltered folder listing, re-checks its scope epoch
//! after every page, and commits under the same guard that made the final check.

use std::{collections::HashSet, sync::Arc};

use mypikpak_domain::{
    drive::{DriveEntry, DriveListQuery, DrivePage, EntryId, FilterCategory},
    drive_sort::sort_entries,
    error::DomainError,
    session::AccountScope,
};

use crate::{
    drive::DriveRemote,
    search::{SearchService, local::rows::filter_entries},
};
use tokio::sync::Mutex;

use super::reconcile_scope::ScopeEpochs;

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

async fn epoch_is_current(
    scope_epochs: &Mutex<ScopeEpochs>,
    account: &AccountScope,
    parent: Option<&str>,
    epoch: u64,
) -> bool {
    scope_epochs.lock().await.is_current(account, parent, epoch)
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
) -> Result<bool, DomainError> {
    let parent = parent_id.map(|id| id.0.as_str());
    let guard = scope_epochs.lock().await;
    if !guard.is_current(account, parent, epoch) {
        return Ok(false);
    }
    let committed = search
        .reconcile_folder(account, parent_id, items, mutation_epoch)
        .await?;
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
    let mutation_epoch = search.state.lock().unwrap().mutation_epoch;
    let parent = query.parent_id.as_ref().map(|id| id.0.as_str());
    let mut request = query.clone();
    request.cursor = None;
    // BRW-B03a: a provider-side category filter would make every non-matching
    // child look deleted, so the reconcile request is always the whole folder.
    request.filter_category = FilterCategory::All;
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    loop {
        if !epoch_is_current(scope_epochs, account, parent, epoch).await {
            return superseded_page(search, account, query);
        }
        let page = inner.list_directory_reconcile(account, &request).await?;
        items.extend(page.items);
        // BRW-B05a: currency is checked after every page response, before the
        // continuation cursor is inspected, so the final page cannot slip a
        // stale write past a page-1 reopen of the same folder.
        if !epoch_is_current(scope_epochs, account, parent, epoch).await {
            return superseded_page(search, account, query);
        }
        let Some(next) = page.next_cursor else {
            break;
        };
        if !seen.insert(next.clone()) {
            return Err(DomainError::DriveInvalidResponse);
        }
        request.cursor = Some(next);
    }
    if !commit_if_current(
        search,
        scope_epochs,
        account,
        query.parent_id.as_ref(),
        epoch,
        &items,
        mutation_epoch,
    )
    .await?
    {
        return superseded_page(search, account, query);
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

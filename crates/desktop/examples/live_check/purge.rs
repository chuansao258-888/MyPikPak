// Purge-only live_check mode (gated by MYPIKPAK_LIVE=1 + MYPIKPAK_LIVE_PURGE=1).
// Permanently deletes ONE disposable fixture: a fresh, randomly named, empty
// root folder created by this run. The only ID ever mutated is the one returned
// by that create; there is no name lookup and no external ID input. It never
// empties the trash, never replays a write, and prints no IDs or names.

use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use mypikpak_core::{drive::DriveRemote, trash::TrashRemote};
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, DriveListQuery, EntryId, EntryKind, FilterCategory,
        FolderCreateOutcome, MutationOutcome, SortDirection, SortField,
    },
    session::AccountScope,
    trash::{TrashEntry, TrashListQuery},
};
use mypikpak_provider_pikpak::{ApiTransport, PikPakDrive};

use super::upload::{CLEANUP_TIMEOUT, CONTROL_TIMEOUT, run_bounded};

const TRASH_SCAN_TIMEOUT: Duration = Duration::from_secs(180);
const TRASH_SCAN_PAGE_CAP: u32 = 200;

/// Result of a trash traversal that reached the last page.
struct TrashScan {
    pages: u32,
    items: usize,
    matches: Vec<TrashEntry>,
}

fn random_folder_name() -> Option<String> {
    let mut bytes = [0_u8; 16];
    getrandom::getrandom(&mut bytes).ok()?;
    Some(format!("P02-purge-{:032x}", u128::from_le_bytes(bytes)))
}

fn is_single_success(results: &[BatchItemResult], id: &EntryId) -> bool {
    matches!(
        results,
        [result] if result.entry_id == *id && result.outcome == MutationOutcome::Succeeded
    )
}

/// Only a `Created` answer is accepted. Conflicts, errors and timeouts are never
/// resolved by looking the name up, so no existing object can be adopted.
async fn create_fixture<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    name: &str,
) -> Option<DriveEntry> {
    let failure = match run_bounded(CONTROL_TIMEOUT, drive.create_folder(scope, None, name)).await {
        Ok(Ok(FolderCreateOutcome::Created(entry))) => {
            if !entry.id.0.trim().is_empty()
                && entry.kind == EntryKind::Folder
                && entry.name == name
            {
                super::verdict("purge.folder.create", "PASS");
                return Some(entry);
            }
            "FAIL (invalid-created-entry)".to_owned()
        }
        Ok(Ok(FolderCreateOutcome::NameConflict { .. })) => "FAIL (unexpected-conflict)".to_owned(),
        Ok(Err(error)) => format!("FAIL ({error:?})"),
        Err(()) => "FAIL (timeout)".to_owned(),
    };
    super::verdict("purge.folder.create", &failure);
    super::verdict(
        "purge.cleanup.note",
        "no mutation attempted; inspect root for a leftover P02-purge test folder",
    );
    None
}

/// Submits the recoverable move exactly once for the single fixture ID.
async fn move_fixture<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    id: &EntryId,
    stage: &str,
) -> bool {
    match run_bounded(
        CLEANUP_TIMEOUT,
        drive.move_to_trash(scope, std::slice::from_ref(id)),
    )
    .await
    {
        Ok(Ok(results)) if is_single_success(&results, id) => {
            super::verdict(stage, "PASS");
            true
        }
        Ok(Ok(results)) => {
            super::verdict(
                stage,
                &format!("FAIL (unverified-result items={})", results.len()),
            );
            false
        }
        Ok(Err(error)) => {
            super::verdict(stage, &format!("FAIL ({error:?})"));
            false
        }
        Err(()) => {
            super::verdict(stage, "FAIL (timeout)");
            false
        }
    }
}

/// Confirms the fresh folder has no children before the verified path continues.
/// A non-empty answer leaves it untouched. If the read itself fails, the only
/// cleanup is the recoverable move; this run then never deletes permanently.
async fn verify_empty<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    id: &EntryId,
) -> bool {
    let query = DriveListQuery {
        parent_id: Some(id.clone()),
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        folders_first: false,
        filter_category: FilterCategory::All,
        cursor: None,
    };
    let failure = match run_bounded(CONTROL_TIMEOUT, drive.list_directory(scope, &query)).await {
        Ok(Ok(page)) if page.items.is_empty() && page.next_cursor.is_none() => {
            super::verdict("purge.folder.empty", "PASS items=0");
            return true;
        }
        Ok(Ok(page)) => {
            super::verdict(
                "purge.folder.empty",
                &format!(
                    "FAIL (not-empty items={} next={})",
                    page.items.len(),
                    page.next_cursor.is_some()
                ),
            );
            super::verdict(
                "purge.cleanup.note",
                "folder left untouched; inspect root for the P02-purge test folder",
            );
            return false;
        }
        Ok(Err(error)) => format!("FAIL ({error:?})"),
        Err(()) => "FAIL (timeout)".to_owned(),
    };
    super::verdict("purge.folder.empty", &failure);
    if !move_fixture(drive, scope, id, "purge.cleanup.trash").await {
        super::verdict(
            "purge.cleanup.note",
            "inspect root and trash for the P02-purge test folder",
        );
    }
    false
}

/// Reads the whole trash and collects every row carrying `id`. Only a traversal
/// that reaches the last page proves presence count or absence; any error,
/// timeout, repeated cursor or page-cap overrun fails without a retry here.
async fn scan_trash<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    id: &EntryId,
    stage: &str,
) -> Option<TrashScan> {
    let deadline = Instant::now() + TRASH_SCAN_TIMEOUT;
    let mut query = TrashListQuery {
        cursor: None,
        filter_category: FilterCategory::All,
        sort_direction: Default::default(),
        rediscover: false,
    };
    let mut seen = HashSet::new();
    let mut scan = TrashScan {
        pages: 0,
        items: 0,
        matches: Vec::new(),
    };
    let failure = loop {
        if scan.pages >= TRASH_SCAN_PAGE_CAP {
            break "page-cap".to_owned();
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break "scan-timeout".to_owned();
        }
        let page = match run_bounded(
            CONTROL_TIMEOUT.min(remaining),
            drive.list_trash(scope, &query),
        )
        .await
        {
            Ok(Ok(page)) => page,
            Ok(Err(error)) => break format!("{error:?}"),
            Err(()) => break "timeout".to_owned(),
        };
        scan.pages += 1;
        scan.items += page.items.len();
        scan.matches
            .extend(page.items.into_iter().filter(|item| item.id == *id));
        let Some(next) = page.next_cursor else {
            return Some(scan);
        };
        if !seen.insert(next.clone()) {
            break "duplicate-cursor".to_owned();
        }
        query.cursor = Some(next);
    };
    super::verdict(
        stage,
        &format!("FAIL ({failure} pages={} items={})", scan.pages, scan.items),
    );
    None
}

/// Runs only after the fixture's move was verified: prove it is in the trash,
/// delete it permanently once, then prove it is gone.
async fn purge_trashed_fixture<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    fixture: &DriveEntry,
) -> bool {
    let id = &fixture.id;
    let Some(before) = scan_trash(drive, scope, id, "purge.trash.present").await else {
        return false;
    };
    let identified = matches!(
        before.matches.as_slice(),
        [item] if item.kind == EntryKind::Folder && item.name == fixture.name
    );
    let counts = format!(
        "matches={} pages={} items={}",
        before.matches.len(),
        before.pages,
        before.items
    );
    if !identified {
        super::verdict(
            "purge.trash.present",
            &format!("FAIL (not-found-or-ambiguous {counts})"),
        );
        return false;
    }
    super::verdict("purge.trash.present", &format!("PASS {counts}"));

    // The single permanent-delete submission: no outcome is ever replayed.
    match run_bounded(
        CLEANUP_TIMEOUT,
        drive.delete_permanently(scope, std::slice::from_ref(id)),
    )
    .await
    {
        Ok(Ok(results)) if is_single_success(&results, id) => {
            super::verdict("purge.delete", "PASS");
        }
        Ok(Ok(results)) => {
            super::verdict(
                "purge.delete",
                &format!("FAIL (unverified-result items={})", results.len()),
            );
            return false;
        }
        Ok(Err(error)) => {
            super::verdict("purge.delete", &format!("FAIL ({error:?})"));
            return false;
        }
        Err(()) => {
            super::verdict("purge.delete", "FAIL (timeout)");
            return false;
        }
    }

    let Some(after) = scan_trash(drive, scope, id, "purge.trash.absent").await else {
        return false;
    };
    let absent = after.matches.is_empty();
    super::verdict(
        "purge.trash.absent",
        &format!(
            "{} matches={} pages={} items={}",
            if absent {
                "PASS"
            } else {
                "FAIL (still-present)"
            },
            after.matches.len(),
            after.pages,
            after.items
        ),
    );
    absent
}

pub(crate) async fn run_purge_check<T: ApiTransport>(
    scope: &AccountScope,
    drive: &PikPakDrive<Arc<T>>,
) -> bool {
    let Some(name) = random_folder_name() else {
        super::verdict("purge.fixtures", "FAIL (random-source)");
        return false;
    };
    let Some(fixture) = create_fixture(drive, scope, &name).await else {
        return false;
    };
    if !verify_empty(drive, scope, &fixture.id).await {
        return false;
    }
    let purged = move_fixture(drive, scope, &fixture.id, "purge.trash.move").await
        && purge_trashed_fixture(drive, scope, &fixture).await;
    if !purged {
        super::verdict(
            "purge.cleanup.note",
            "no automatic cleanup; inspect root and trash for the P02-purge test folder",
        );
    }
    purged
}

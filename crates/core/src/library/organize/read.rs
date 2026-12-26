//! LIB-B68/B70: folders that the index does not know completely are read through
//! the organize port: before a preview, and after a run or an undo.

use std::{
    collections::{BTreeSet, HashSet},
    sync::Arc,
};

use mypikpak_domain::{
    error::DomainError,
    library::{OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeNoticeReason},
};
use tokio::task::JoinSet;

use super::{OrganizePlanStart, PreviewTurn, run::is_rate_limited};
use crate::{
    library::LibraryService,
    limits::{
        LIBRARY_ORGANIZE_MAX_DEPTH, LIBRARY_ORGANIZE_READ_MAX, LIBRARY_ORGANIZE_READ_PARALLEL,
    },
    shared::{store_call::store_call, tasks::join_spawn},
};

#[derive(Default)]
struct FolderReads {
    read: Vec<String>,
    /// The server cannot be reached or refuses.
    refused: bool,
}

impl LibraryService {
    /// LIB-B68: the preview. Folders the index lacks are read and the plan is
    /// made again; each round can find containers one level deeper. A newer
    /// preview of the session ends this one with `Cancelled`.
    // reuse-ignore: reads folders around organize_plan, which stays the one blocking planner
    pub async fn organize_preview(
        self: &Arc<Self>,
        expected: &str,
        folder_ids: Vec<String>,
        destination_id: String,
        all_together: bool,
    ) -> Result<OrganizePlanStart, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        let turn = self.organize_state.begin_preview(expected, epoch);
        let mut asked: HashSet<String> = HashSet::new();
        let mut rounds = 0;
        loop {
            let service = Arc::clone(self);
            let session = expected.to_owned();
            let picked = folder_ids.clone();
            let destination = destination_id.clone();
            let plan = store_call(move || {
                service.organize_plan_of(&session, &picked, &destination, all_together, Some(turn))
            })
            .await?;
            if rounds == LIBRARY_ORGANIZE_MAX_DEPTH {
                return Ok(plan);
            }
            rounds += 1;
            let room = LIBRARY_ORGANIZE_READ_MAX - asked.len();
            let missing: Vec<String> = plan
                .notices
                .iter()
                .filter(|notice| notice.reason == OrganizeNoticeReason::IncompleteIndex)
                .map(|notice| notice.folder_id.clone())
                .filter(|id| asked.insert(id.clone()))
                .take(room)
                .collect();
            let reads = self
                .read_folders(
                    expected,
                    epoch,
                    &account,
                    missing,
                    LIBRARY_ORGANIZE_READ_PARALLEL,
                    Some(turn),
                )
                .await?;
            if !self.organize_state.preview_goes_on(expected, turn) {
                self.refence(expected, epoch, &account)?;
                return Err(DomainError::Cancelled);
            }
            if reads.refused || reads.read.is_empty() {
                return Ok(plan);
            }
        }
    }

    /// LIB-B70: the folders that a run or an undo took entries from or put
    /// entries into; a folder without a video is a work until its list is known.
    pub(super) async fn read_touched_folders(
        &self,
        expected: &str,
        epoch: u64,
        account: &str,
        entries: &[OrganizeJournalEntry],
    ) {
        let touched = touched_folders(entries);
        let store = Arc::clone(&self.store);
        let scope = account.to_owned();
        let Ok(mut open) =
            store_call(move || store.organize_uncovered_folders(&scope, &touched)).await
        else {
            return;
        };
        open.truncate(LIBRARY_ORGANIZE_READ_MAX);
        if let Ok(reads) = self
            .read_folders(expected, epoch, account, open, 1, None)
            .await
        {
            self.request_parents_sync(account, &reads.read);
        }
    }

    /// Answers the folders that were read. One that fails is left out; a server
    /// that refuses is not asked for the rest, nor is it after a newer preview.
    async fn read_folders(
        &self,
        expected: &str,
        epoch: u64,
        account: &str,
        folder_ids: Vec<String>,
        parallel: usize,
        preview: Option<PreviewTurn>,
    ) -> Result<FolderReads, DomainError> {
        let mut reads = FolderReads::default();
        let Ok(cloud) = self.organize_state.cloud() else {
            return Ok(reads);
        };
        let mut waiting = folder_ids.into_iter();
        let mut running = JoinSet::new();
        loop {
            let goes_on = !reads.refused
                && preview.is_none_or(|turn| self.organize_state.preview_goes_on(expected, turn));
            while goes_on && running.len() < parallel {
                let Some(id) = waiting.next() else {
                    break;
                };
                let cloud = Arc::clone(&cloud);
                let session = expected.to_owned();
                join_spawn(&mut running, async move {
                    let result = cloud.read_folder(&session, &id).await;
                    (id, result)
                });
            }
            let Some(done) = running.join_next().await else {
                return Ok(reads);
            };
            self.refence(expected, epoch, account)?;
            match done {
                Ok((id, Ok(()))) => reads.read.push(id),
                Ok((_, Err(error))) => {
                    reads.refused |= error == DomainError::NetworkFailed || is_rate_limited(&error);
                }
                Err(_) => {}
            }
        }
    }
}

fn touched_folders(entries: &[OrganizeJournalEntry]) -> Vec<String> {
    let folders: BTreeSet<&String> = entries
        .iter()
        .filter(|entry| {
            matches!(
                entry.outcome,
                OrganizeEntryOutcome::Moved | OrganizeEntryOutcome::Undone
            )
        })
        .flat_map(|entry| [&entry.parent_before, &entry.intended_parent])
        .collect();
    folders.into_iter().cloned().collect()
}

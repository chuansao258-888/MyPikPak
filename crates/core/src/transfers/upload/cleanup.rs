//! LC-35: the server side of a removed unfinished upload. The marker is
//! written with the removed row; the run below works it off once in the
//! background and once more at each start, until the server has answered or
//! too many starts got no answer.

use std::{future::Future, sync::Arc};

use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskState},
    drive::{EntryId, EntryPhase, MutationOutcome},
    error::DomainError,
    session::AccountScope,
    transfers::{TransferId, TransferState, UploadTaskRecord},
};

use super::UploadAssembly;
use crate::{
    cloud::CloudRemote,
    limits::UPLOAD_CLEANUP_MAX_STARTS,
    session::SessionService,
    transfers::{
        engine::core::Engine,
        ports::{DiagSink, StorageError, TransferStore, UploadRemoteCleanup},
        state::{stable_code, storage_error, transient_upload_error},
        store_call::store_call,
    },
    trash::TrashRemote,
};

/// The marker to save with `record`: only for a removed upload without a
/// receipt that still names both its server task and its placeholder.
pub(super) fn cleanup_marker(
    assembly: Option<&UploadAssembly>,
    record: &UploadTaskRecord,
) -> Option<UploadRemoteCleanup> {
    let assembly = assembly?;
    if record.state != TransferState::Removed
        || record.receipt.is_some()
        || assembly.cloud.is_none()
        || assembly.trash.is_none()
    {
        return None;
    }
    Some(UploadRemoteCleanup {
        transfer_id: record.transfer_id.clone(),
        account: record.account.clone(),
        remote_task_id: record.remote_task_id.clone().filter(|id| !id.is_empty())?,
        remote_file_id: record.remote_file_id.clone().filter(|id| !id.is_empty())?,
        task_delete_sent: false,
        unanswered_starts: 0,
    })
}

impl Engine {
    /// The first run, right after the removal. Never shown to the user; a
    /// failure stays open for the next start, like the TRF-D02 staging cleanup.
    pub(super) fn spawn_upload_cleanup(&self, cleanup: UploadRemoteCleanup) {
        let Some(run) = self
            .current
            .as_ref()
            .and_then(|current| self.cleanup_run(&current.session_id, current.epoch))
        else {
            return;
        };
        let account = cleanup.account.clone();
        self.start_cleanup(&account, async move {
            let _ = run.settle(&cleanup, Attempt::First).await;
        });
    }

    /// The cleanups an earlier run could not finish, once per session.
    pub(in crate::transfers) async fn retry_upload_remote_cleanups(
        &self,
        session_id: &str,
        epoch: u64,
        account: &AccountScope,
    ) {
        let loaded = store_call(&self.store, {
            let account = account.clone();
            move |store| store.load_upload_remote_cleanups(&account)
        })
        .await;
        let pending = match loaded {
            Ok(pending) => pending,
            Err(error) => return log_failure(self.diag.as_ref(), stable_code(error)),
        };
        if pending.is_empty() {
            return;
        }
        let Some(run) = self.cleanup_run(session_id, epoch) else {
            return;
        };
        self.start_cleanup(account, async move {
            for cleanup in pending {
                if let Err(error) = run.settle(&cleanup, Attempt::Start).await
                    && session_ended(error)
                {
                    return;
                }
            }
        });
    }

    /// The registry refuses a task while its account is closed, which happens
    /// when a sign-in is seen here before the host has opened the account. The
    /// markers then wait for the next session.
    fn start_cleanup(
        &self,
        account: &AccountScope,
        run: impl Future<Output = ()> + Send + 'static,
    ) {
        let scope = self.spawns.account_scope(account);
        if self
            .spawns
            .try_spawn("transfer.upload-cleanup", scope, run)
            .is_none()
        {
            log_failure(self.diag.as_ref(), "account_closed");
        }
    }

    fn cleanup_run(&self, session_id: &str, epoch: u64) -> Option<CleanupRun> {
        let assembly = self.upload.as_ref()?;
        Some(CleanupRun {
            session: Arc::clone(&self.session),
            session_id: session_id.to_owned(),
            epoch,
            store: Arc::clone(&self.store),
            cloud: assembly.cloud.clone()?,
            trash: assembly.trash.clone()?,
            diag: self.diag.clone(),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Attempt {
    /// Right after the removal; every failure waits for the next start.
    First,
    Start,
}

/// What becomes of the marker after a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marker {
    Close,
    Count,
    Leave,
}

struct CleanupRun {
    session: Arc<SessionService>,
    session_id: String,
    epoch: u64,
    store: Arc<dyn TransferStore>,
    cloud: Arc<dyn CloudRemote>,
    trash: Arc<dyn TrashRemote>,
    diag: Option<DiagSink>,
}

impl CleanupRun {
    /// Runs one cleanup and settles its marker. `Err` means that nothing was
    /// written about this run.
    async fn settle(
        &self,
        cleanup: &UploadRemoteCleanup,
        attempt: Attempt,
    ) -> Result<(), DomainError> {
        let cleaned = self.clean(cleanup).await;
        if let Err(error) = cleaned {
            log_failure(self.diag.as_ref(), stable_code(error));
        }
        let written = match marker_after(cleaned, attempt, cleanup.unanswered_starts) {
            Marker::Leave => return cleaned,
            Marker::Count => {
                self.write(&cleanup.transfer_id, |store, id| {
                    store.bump_unanswered_upload_cleanup(id)
                })
                .await
            }
            Marker::Close => {
                self.write(&cleanup.transfer_id, |store, id| {
                    store.clear_upload_remote_cleanup(id)
                })
                .await
            }
        };
        if let Err(error) = written {
            log_failure(self.diag.as_ref(), stable_code(error));
        }
        written
    }

    /// Query the server task; a completed, unknown, removed or missing task
    /// deletes nothing. Otherwise delete the task record (files kept), then
    /// read the placeholder by its id directly before the permanent delete,
    /// which runs only for an entry the server reports as pending.
    async fn clean(&self, cleanup: &UploadRemoteCleanup) -> Result<(), DomainError> {
        let account = &cleanup.account;
        let task_id = CloudTaskId(cleanup.remote_task_id.clone());
        self.signed_in()?;
        match self.cloud.get_task(account, &task_id).await {
            Ok(task) => match task.state {
                CloudTaskState::Completed
                | CloudTaskState::OutcomeUnknown
                | CloudTaskState::Removed => return Ok(()),
                CloudTaskState::Queued
                | CloudTaskState::Running
                | CloudTaskState::Paused
                | CloudTaskState::Failed => {
                    self.write(&cleanup.transfer_id, |store, id| {
                        store.mark_upload_cleanup_task_sent(id)
                    })
                    .await?;
                    self.cloud
                        .remove_task_record(account, &task_id, false)
                        .await?;
                }
            },
            // K1: gone because an earlier run deleted it; go on with the entry.
            Err(DomainError::TaskNotFound) if cleanup.task_delete_sent => {}
            Err(DomainError::TaskNotFound) => return Ok(()),
            Err(error) => return Err(error),
        }
        let entry_id = EntryId(cleanup.remote_file_id.clone());
        self.signed_in()?;
        match self.trash.entry_phase(account, &entry_id).await? {
            EntryPhase::Pending => {}
            EntryPhase::Complete | EntryPhase::Missing | EntryPhase::Unknown => return Ok(()),
        }
        self.signed_in()?;
        let results = self.trash.delete_permanently(account, &[entry_id]).await?;
        for item in results {
            match item.outcome {
                MutationOutcome::Succeeded => {}
                MutationOutcome::Failed => return Err(DomainError::FileFailed),
                MutationOutcome::Unknown => return Err(DomainError::MutationUnknown),
            }
        }
        Ok(())
    }

    /// K2: the provider asks with whatever session is live, so every step
    /// first checks that it is still the one this run started with.
    fn signed_in(&self) -> Result<(), DomainError> {
        self.session
            .with_committed_account(&self.session_id, Some(self.epoch), |_, _| Ok(()))
    }

    async fn write(
        &self,
        id: &TransferId,
        job: fn(&dyn TransferStore, &TransferId) -> Result<(), StorageError>,
    ) -> Result<(), DomainError> {
        let store = Arc::clone(&self.store);
        let id = id.clone();
        self.session
            .with_committed_write(&self.session_id, Some(self.epoch), move |_| {
                job(store.as_ref(), &id).map_err(storage_error)
            })
            .await
    }
}

/// Only an answer of the server closes a marker, a refusal included; the limit
/// of the starts keeps an offline machine from asking for ever. K2: a session
/// that ended says nothing about the cleanup and is not counted either.
fn marker_after(
    cleaned: Result<(), DomainError>,
    attempt: Attempt,
    unanswered_starts: u32,
) -> Marker {
    let Err(error) = cleaned else {
        return Marker::Close;
    };
    if attempt == Attempt::First || session_ended(error) {
        Marker::Leave
    } else if unanswered(error) && unanswered_starts.saturating_add(1) < UPLOAD_CLEANUP_MAX_STARTS {
        Marker::Count
    } else {
        Marker::Close
    }
}

/// Nothing was learned about the task or the entry: no usable answer arrived,
/// the answer of a delete was lost, or the local store failed before it.
fn unanswered(error: DomainError) -> bool {
    transient_upload_error(&error)
        || matches!(
            error,
            DomainError::DriveInvalidResponse
                | DomainError::MutationUnknown
                | DomainError::OutcomeUnknown
                | DomainError::StorageFailed
        )
}

fn session_ended(error: DomainError) -> bool {
    matches!(
        error,
        DomainError::SessionChanged
            | DomainError::StaleSession
            | DomainError::AuthExpired
            | DomainError::AuthDenied
            | DomainError::IdentityUnavailable
    )
}

fn log_failure(diag: Option<&DiagSink>, code: &str) {
    if let Some(sink) = diag {
        sink(format!("op=transfer.upload_cleanup code={code}"));
    }
}

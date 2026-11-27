//! Commit-phase steps of the download worker (CA-3): publish complete
//! bytes, prepare the destination, await the engine permit and finalize
//! under candidate names.

use mypikpak_domain::transfers::{FileIdentity, PrivatePath, StagingFile};
use tokio::sync::oneshot;

use crate::transfers::{
    engine::core::WorkerReport,
    ports::{CommitOutcome, PreparedCommit},
};

use super::Run;

impl Run {
    /// Commit handshake: publish the complete bytes, persist staging, then
    /// commit under engine-supplied candidate names.
    pub(super) async fn commit(&mut self, bytes: u64, staging_identity: Option<FileIdentity>) {
        let (proceed_tx, proceed_rx) = oneshot::channel();
        let _ = self.context.reports.send(WorkerReport::BytesComplete {
            id: self.id.clone(),
            attempt: self.attempt,
            bytes,
            identity: staging_identity.clone(),
            reply: proceed_tx,
        });
        if !proceed_rx.await.unwrap_or(false) {
            return;
        }
        let staging = StagingFile {
            identity: staging_identity,
            ..self.staging.clone()
        };
        let destination = self.context.task.destination_path.clone();
        let relative_dir = self.context.task.relative_dir.clone();
        if let Err(error) = self
            .context
            .files
            .create_directory(&destination, &relative_dir)
            .await
        {
            let _ = self.context.reports.send(WorkerReport::Failed {
                id: self.id.clone(),
                attempt: self.attempt,
                error,
            });
            return;
        }
        let prepared = match self
            .context
            .files
            .prepare_commit(&staging, &destination, &relative_dir, &staging.owner)
            .await
        {
            Ok(prepared) => prepared,
            Err(error) => {
                let _ = self.context.reports.send(WorkerReport::Failed {
                    id: self.id.clone(),
                    attempt: self.attempt,
                    error,
                });
                return;
            }
        };
        if !self.await_permit(&prepared).await {
            return;
        }
        self.finalize_commit(&prepared, &destination, &relative_dir)
            .await;
    }

    /// Control handling: wait for the engine's commit permit; on refusal
    /// discard a cross-volume preparation.
    async fn await_permit(&mut self, prepared: &PreparedCommit) -> bool {
        let (permit_tx, permit_rx) = oneshot::channel();
        let _ = self.context.reports.send(WorkerReport::Permit {
            id: self.id.clone(),
            attempt: self.attempt,
            prepared: prepared.clone(),
            reply: permit_tx,
        });
        if permit_rx.await.unwrap_or(false) {
            return true;
        }
        if prepared.cross_volume {
            let _ = self.context.files.discard_prepared(prepared).await;
        }
        false
    }

    /// Terminal states of the commit: retry with fresh candidates while the
    /// final name is taken, otherwise report the outcome.
    async fn finalize_commit(
        &mut self,
        prepared: &PreparedCommit,
        destination: &PrivatePath,
        relative_dir: &str,
    ) {
        let mut candidate = self.context.initial_candidate.clone();
        loop {
            match self
                .context
                .files
                .finalize_commit(prepared, destination, relative_dir, &candidate)
                .await
            {
                Ok(CommitOutcome::Committed(final_file)) => {
                    let _ = self.context.reports.send(WorkerReport::Committed {
                        id: self.id.clone(),
                        attempt: self.attempt,
                        final_file,
                    });
                    return;
                }
                Ok(CommitOutcome::NameTaken) => {
                    let (next_tx, next_rx) = oneshot::channel();
                    let _ = self.context.reports.send(WorkerReport::NextCandidate {
                        id: self.id.clone(),
                        attempt: self.attempt,
                        reply: next_tx,
                    });
                    candidate = next_rx.await.unwrap_or_default();
                    if candidate.is_empty() {
                        return;
                    }
                }
                Err(error) => {
                    let _ = self.context.reports.send(WorkerReport::Failed {
                        id: self.id.clone(),
                        attempt: self.attempt,
                        error,
                    });
                    return;
                }
            }
        }
    }
}

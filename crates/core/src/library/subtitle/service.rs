//! SCRX R1/R15: the service entry points around the subtitle queue —
//! enqueue, status, and starting the worker.

use super::sources::SubtitlePorts;
use super::worker::SubtitleWorker;
use crate::library::{LibraryService, ports::SubtitleJob};
use mypikpak_domain::error::DomainError;
use std::sync::Arc;
use tokio::sync::{Notify, watch};

/// SCRX R2: owning this handle keeps the worker tasked; dropping it (session
/// switch) stops the worker.
pub struct SubtitleHandle {
    _cancel: watch::Sender<()>,
    #[allow(dead_code)]
    wake: Arc<Notify>,
}

impl LibraryService {
    fn subtitle_enqueue_target(
        &self,
        expected: &str,
        folders: &[String],
    ) -> Result<(u64, String, i64), DomainError> {
        if folders.is_empty() || folders.len() > 500 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        Ok((epoch, account, self.store.now_ms()))
    }

    /// SCRX R1/R15: queue folders; the worker picks them up next wake.
    pub fn subtitle_enqueue(&self, expected: &str, folders: &[String]) -> Result<(), DomainError> {
        let (epoch, account, now) = self.subtitle_enqueue_target(expected, folders)?;
        for folder in folders {
            self.store.subtitle_enqueue(&account, folder, now)?;
        }
        self.refence(expected, epoch, &account)?;
        // `notify_one` keeps a permit if the worker is between drains, so the
        // enqueue can never be missed.
        self.subtitle_wake.notify_one();
        Ok(())
    }

    pub(crate) async fn subtitle_enqueue_async(
        &self,
        expected: &str,
        folders: &[String],
    ) -> Result<(), DomainError> {
        let (epoch, account, now) = self.subtitle_enqueue_target(expected, folders)?;
        let store = Arc::clone(&self.store);
        let account_for_write = account.clone();
        let folders = folders.to_vec();
        crate::shared::store_call::store_call(move || {
            for folder in &folders {
                store.subtitle_enqueue(&account_for_write, folder, now)?;
            }
            Ok(())
        })
        .await?;
        self.refence(expected, epoch, &account)?;
        self.subtitle_wake.notify_one();
        Ok(())
    }

    /// SCRX R14: per-folder job state for the work page subtitle row.
    pub fn subtitle_status(
        &self,
        expected: &str,
        folders: &[String],
    ) -> Result<Vec<SubtitleJob>, DomainError> {
        if folders.len() > 500 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let jobs = self.store.subtitle_jobs(&account, folders)?;
        self.refence(expected, epoch, &account)?;
        Ok(jobs)
    }

    /// SCRX R2: start the per-account background worker.
    pub fn subtitle_start(
        &self,
        expected: &str,
        ports: SubtitlePorts,
    ) -> Result<SubtitleHandle, DomainError> {
        let (_, account) = self.account_epoch(expected)?;
        let worker = Arc::new(SubtitleWorker::new(
            self.store.clone(),
            ports.sources,
            ports.cloud,
            ports.staging,
            expected.to_owned(),
            account,
            Arc::clone(&self.writes),
        ));
        let (cancel, receiver) = watch::channel(());
        let wake = self.subtitle_wake.clone();
        let tick_wake = wake.clone();
        self.tasks.spawn(
            "library.subtitle-worker",
            crate::shared::tasks::TaskScope::Global,
            async move {
                worker.run(receiver, tick_wake).await;
            },
        );
        Ok(SubtitleHandle {
            _cancel: cancel,
            wake,
        })
    }
}

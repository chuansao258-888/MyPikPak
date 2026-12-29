//! SCRX R1/R15: the service entry points around the subtitle queue —
//! enqueue, status, and starting the worker.

use super::sources::{SubtitleEventSink, SubtitlePorts};
use super::worker::SubtitleWorker;
use crate::library::{
    LibraryService,
    ports::{SubtitleJob, SubtitleJobState},
};
use mypikpak_domain::error::DomainError;
use std::sync::Arc;
use tokio::sync::{Notify, mpsc::UnboundedSender, watch};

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
        self.subtitle_report_enqueued(expected, &account, folders);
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
        let folders_for_write = folders.clone();
        crate::shared::store_call::store_call(move || {
            for folder in &folders_for_write {
                store.subtitle_enqueue(&account_for_write, folder, now)?;
            }
            Ok(())
        })
        .await?;
        self.refence(expected, epoch, &account)?;
        self.subtitle_report_enqueued_async(expected, &account, &folders)
            .await;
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
        let events = ports.events.clone();
        let worker = Arc::new(
            SubtitleWorker::new(
                self.store.clone(),
                ports.sources,
                ports.cloud,
                ports.staging,
                expected.to_owned(),
                account.clone(),
                Arc::clone(&self.writes),
            )
            .with_events(events.clone())
            .with_terminal(Arc::clone(&self.terminal)),
        );
        *crate::shared::sync::lock(&self.subtitle_events) = Some(SubtitleEventSink {
            session_id: expected.to_owned(),
            account,
            events,
        });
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

    /// LC-96 R2: stop relaying subtitle states when the worker is replaced.
    pub fn subtitle_events_clear(&self) {
        *crate::shared::sync::lock(&self.subtitle_events) = None;
    }

    fn subtitle_event_sender(
        &self,
        expected: &str,
        account: &str,
    ) -> Option<UnboundedSender<SubtitleJob>> {
        let sink = crate::shared::sync::lock(&self.subtitle_events);
        let sink = sink.as_ref()?;
        (sink.session_id == expected && sink.account == account).then(|| sink.events.clone())
    }

    fn subtitle_report_enqueued(&self, expected: &str, account: &str, folders: &[String]) {
        let Some(events) = self.subtitle_event_sender(expected, account) else {
            return;
        };
        let Ok(jobs) = self.store.subtitle_jobs(account, folders) else {
            return;
        };
        for job in jobs {
            let _ = events.send(job);
        }
    }

    async fn subtitle_report_enqueued_async(
        &self,
        expected: &str,
        account: &str,
        folders: &[String],
    ) {
        let Some(events) = self.subtitle_event_sender(expected, account) else {
            return;
        };
        let store = Arc::clone(&self.store);
        let account_for_read = account.to_owned();
        let folders = folders.to_vec();
        let Ok(jobs) = crate::shared::store_call::store_call(move || {
            store.subtitle_jobs(&account_for_read, &folders)
        })
        .await
        else {
            return;
        };
        if self.subtitle_event_sender(expected, account).is_none() {
            return;
        }
        for job in jobs
            .into_iter()
            .filter(|job| job.state == SubtitleJobState::Pending)
        {
            let _ = events.send(job);
        }
    }
}

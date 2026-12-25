use super::{
    events::*,
    state::{Job, Sink},
    worker::Worker,
};
use crate::{
    library::{
        LibraryService,
        scrape::{queue::Sources, throttle::ThrottledHttp},
    },
    limits::LIBRARY_SCRAPE_JOB_MAX_FOLDERS,
    shared::tasks::TaskScope,
};
use mypikpak_domain::{error::DomainError, library::ScrapeProgressEvent};
use std::{collections::HashSet, sync::Arc};
use tokio::sync::mpsc::UnboundedSender;

pub struct PreviewQueue {
    pub sources: Sources,
    pub http: Arc<ThrottledHttp>,
}

impl LibraryService {
    pub(super) fn with_preview_job<T>(
        &self,
        session: &str,
        epoch: Option<u64>,
        id: Option<&str>,
        f: impl FnOnce(&mut Job) -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        self.session
            .with_committed_account(session, epoch, |epoch, _| {
                self.jobs.access(session, epoch, id, f)
            })
    }

    pub fn preview_is_open(&self, expected: &str, job: &str) -> bool {
        self.with_preview_job(expected, None, Some(job), |_| Ok(()))
            .is_ok()
    }

    pub fn preview_status(
        &self,
        expected: &str,
        job: Option<&str>,
    ) -> Result<ScrapeStatus, DomainError> {
        self.with_preview_job(expected, None, job, |job| Ok(job.status()))
    }

    pub fn preview_results(
        &self,
        expected: &str,
        job: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ScrapeResultsPage, DomainError> {
        self.with_preview_job(expected, None, Some(job), |job| job.results(cursor, limit))
    }

    pub fn retry_preview(
        &self,
        expected: &str,
        job: &str,
        folders: Vec<String>,
    ) -> Result<(), DomainError> {
        validate_preview_folders(&folders)?;
        self.with_preview_job(expected, None, Some(job), |active| active.retry(&folders))
    }

    pub fn choose(
        &self,
        expected: &str,
        job: &str,
        folder: &str,
        candidate: &str,
    ) -> Result<(), DomainError> {
        self.with_preview_job(expected, None, Some(job), |active| {
            active.choose(folder, candidate)
        })
    }

    pub fn cancel(&self, expected: &str, job: &str) {
        self.jobs.drop_job(expected, job);
    }

    pub fn preview(
        self: &Arc<Self>,
        expected: &str,
        folders: Vec<String>,
        queue: Arc<PreviewQueue>,
        events: UnboundedSender<ScrapeProgressEvent>,
    ) -> Result<String, DomainError> {
        self.start_preview(expected, folders, queue, Sink::Progress(events))
    }

    pub fn preview_ordered(
        self: &Arc<Self>,
        expected: &str,
        folders: Vec<String>,
        queue: Arc<PreviewQueue>,
        events: UnboundedSender<ScrapeJobEvent>,
    ) -> Result<String, DomainError> {
        self.start_preview(expected, folders, queue, Sink::Ordered(events))
    }

    // reuse-ignore: scrape sessions own a different job and result lifetime from actor photos.
    fn start_preview(
        self: &Arc<Self>,
        expected: &str,
        folders: Vec<String>,
        queue: Arc<PreviewQueue>,
        sink: Sink,
    ) -> Result<String, DomainError> {
        validate_preview_folders(&folders)?;
        let mut changes = self.session.observe_commits();
        let now = self.store.now_ms();
        let (epoch, account, id, started) =
            self.session
                .with_committed_account(expected, None, |epoch, account| {
                    let seed = format!("preview:{expected}:{epoch}:{now}");
                    let id = crate::shared::ids::new_id(seed.as_bytes());
                    let started = self.jobs.start(expected, epoch, &id, &folders, sink)?;
                    Ok((epoch, account.clone(), id, started))
                })?;
        if let Some(mut stop) = started.watch_session {
            let service = Arc::downgrade(self);
            let session = expected.to_owned();
            self.tasks.spawn("library.preview-watch", TaskScope::Global, async move {
                loop {
                    tokio::select! {
                        _ = stop.changed() => return,
                        event = changes.recv() => {
                            let Some(service) = service.upgrade() else { return };
                            if event.is_none() || !matches!(service.account_epoch(&session), Ok((current, _)) if current == epoch) {
                                service.jobs.drop_session(epoch);
                                return;
                            }
                        }
                    }
                }
            });
        }

        let worker = Worker {
            service: Arc::downgrade(self),
            session: expected.to_owned(),
            job: id.clone(),
            epoch,
            account,
            store: self.store.clone(),
            queue,
            memory: started.memory,
        };
        self.tasks.spawn(
            "library.preview-folders",
            TaskScope::Global,
            worker.run(folders, started.stop, started.queued),
        );
        Ok(id)
    }
}

fn validate_preview_folders(folders: &[String]) -> Result<(), DomainError> {
    if folders.is_empty()
        || folders.len() > LIBRARY_SCRAPE_JOB_MAX_FOLDERS
        || folders.iter().any(|id| id.trim().is_empty())
        || folders.iter().collect::<HashSet<_>>().len() != folders.len()
    {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

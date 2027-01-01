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
        let now = self.store.now_ms();
        self.session
            .with_committed_account(session, epoch, |epoch, _| {
                self.jobs.access(session, epoch, id, |job| {
                    job.touch(now);
                    f(job)
                })
            })
    }

    /// Ruling 1: non-zero while an open scrape preview was used within `idle_ms`.
    // reuse-ignore: core scrape preview idle gauge; desktop ScrapeContext::busy_count wraps it
    pub fn preview_busy_count(&self, idle_ms: i64) -> usize {
        self.jobs.active_work_count(self.store.now_ms(), idle_ms)
    }

    /// Returns folder ids that currently have a `Matched` outcome and are not yet written.
    pub fn preview_matched_ids(
        &self,
        expected: &str,
        job: &str,
    ) -> Result<Vec<String>, DomainError> {
        self.with_preview_job(expected, None, Some(job), |job| Ok(job.matched_ids()))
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

    pub fn candidate_cover(
        &self,
        expected: &str,
        job: &str,
        folder: &str,
        candidate: &str,
    ) -> Result<Option<String>, DomainError> {
        self.with_preview_job(expected, None, Some(job), |active| {
            active.candidate_cover(folder, candidate)
        })
    }

    /// Candidate ids and whether their already-resolved metadata has a cover.
    /// The cover address itself stays inside the core.
    pub fn candidate_cover_presence(
        &self,
        expected: &str,
        job: &str,
        folder: &str,
    ) -> Result<Vec<(String, bool)>, DomainError> {
        self.with_preview_job(expected, None, Some(job), |active| {
            active.candidate_cover_presence(folder)
        })
    }

    pub async fn candidate_picture(
        self: &Arc<Self>,
        expected: &str,
        job: &str,
        folder: &str,
        candidate: &str,
        queue: Arc<PreviewQueue>,
    ) -> Result<Vec<u8>, DomainError> {
        let url = self
            .candidate_cover(expected, job, folder, candidate)?
            .ok_or(DomainError::SourceUnreadable)?;
        candidate_picture_bytes(queue.as_ref(), url).await
    }

    pub fn cancel(&self, expected: &str, job: &str) {
        self.jobs.drop_job(expected, job);
    }

    /// B14: drops a job only when it belongs to `owner`.
    pub fn cancel_by(&self, expected: &str, job: &str, owner: ScrapeOwner) {
        self.jobs.drop_job_by(expected, job, owner);
    }

    /// B8: starts an exclusive CLI preview job. Returns `RequestConflict` if any
    /// preview job (page or CLI) is already open for the session.
    // reuse-ignore: core exclusive CLI preview start; desktop ScrapeContext::preview_start_cli wraps it
    pub fn preview_ordered_cli(
        self: &Arc<Self>,
        expected: &str,
        request_id: &str,
        folders: Vec<String>,
        queue: Arc<PreviewQueue>,
        events: UnboundedSender<ScrapeJobEvent>,
    ) -> Result<ScrapeJobStart, DomainError> {
        self.start_preview(
            expected,
            Some(request_id),
            folders,
            ScrapePlacement::Back,
            ScrapeOwner::Cli,
            queue,
            Sink::Ordered(events),
        )
    }

    pub fn preview(
        self: &Arc<Self>,
        expected: &str,
        folders: Vec<String>,
        queue: Arc<PreviewQueue>,
        events: UnboundedSender<ScrapeProgressEvent>,
    ) -> Result<String, DomainError> {
        self.start_preview(
            expected,
            None,
            folders,
            ScrapePlacement::Back,
            ScrapeOwner::Page,
            queue,
            Sink::Progress(events),
        )
        .map(|started| started.job_id)
    }

    pub fn preview_ordered(
        self: &Arc<Self>,
        expected: &str,
        folders: Vec<String>,
        queue: Arc<PreviewQueue>,
        events: UnboundedSender<ScrapeJobEvent>,
    ) -> Result<String, DomainError> {
        self.start_preview(
            expected,
            None,
            folders,
            ScrapePlacement::Back,
            ScrapeOwner::Page,
            queue,
            Sink::Ordered(events),
        )
        .map(|started| started.job_id)
    }

    pub fn preview_placed(
        self: &Arc<Self>,
        expected: &str,
        request_id: &str,
        folders: Vec<String>,
        placement: ScrapePlacement,
        queue: Arc<PreviewQueue>,
        events: UnboundedSender<ScrapeProgressEvent>,
    ) -> Result<ScrapeJobStart, DomainError> {
        self.start_preview(
            expected,
            Some(request_id),
            folders,
            placement,
            ScrapeOwner::Page,
            queue,
            Sink::Progress(events),
        )
    }

    pub fn preview_ordered_placed(
        self: &Arc<Self>,
        expected: &str,
        request_id: &str,
        folders: Vec<String>,
        placement: ScrapePlacement,
        queue: Arc<PreviewQueue>,
        events: UnboundedSender<ScrapeJobEvent>,
    ) -> Result<ScrapeJobStart, DomainError> {
        self.start_preview(
            expected,
            Some(request_id),
            folders,
            placement,
            ScrapeOwner::Page,
            queue,
            Sink::Ordered(events),
        )
    }

    // reuse-ignore: scrape sessions own a different job and result lifetime from actor photos.
    #[allow(clippy::too_many_arguments)]
    fn start_preview(
        self: &Arc<Self>,
        expected: &str,
        request_id: Option<&str>,
        folders: Vec<String>,
        placement: ScrapePlacement,
        owner: ScrapeOwner,
        queue: Arc<PreviewQueue>,
        sink: Sink,
    ) -> Result<ScrapeJobStart, DomainError> {
        validate_preview_folders(&folders)?;
        if request_id.is_some_and(|id| id.trim().is_empty() || id.len() > 128) {
            return Err(DomainError::InvalidInput);
        }
        let mut changes = self.session.observe_commits();
        let now = self.store.now_ms();
        let (epoch, account, job_id, started) =
            self.session
                .with_committed_account(expected, None, |epoch, account| {
                    let seed = format!("preview:{expected}:{epoch}:{now}");
                    let id = crate::shared::ids::new_id(seed.as_bytes());
                    let (job_id, started) = self.jobs.join(
                        expected, epoch, &id, request_id, &folders, placement, owner, now, sink,
                    )?;
                    self.jobs.access(expected, epoch, Some(&job_id), |job| {
                        job.set_source(queue.sources.primary.clone());
                        Ok(())
                    })?;
                    Ok((epoch, account.clone(), job_id, started))
                })?;
        let Some(mut started) = started else {
            return Ok(ScrapeJobStart {
                job_id,
                created: false,
            });
        };
        if let Some(mut stop) = started.watch_session.take() {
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
            job: job_id.clone(),
            epoch,
            account,
            store: self.store.clone(),
            queue,
            memory: started.memory,
        };
        self.tasks.spawn(
            "library.preview-folders",
            TaskScope::Global,
            worker.run(started.stop, started.wake),
        );
        Ok(ScrapeJobStart {
            job_id,
            created: true,
        })
    }
}

pub(super) async fn candidate_picture_bytes(
    queue: &PreviewQueue,
    url: String,
) -> Result<Vec<u8>, DomainError> {
    queue.sources.covers.image(queue.http.as_ref(), &url).await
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

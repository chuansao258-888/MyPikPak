//! APH-R1..R9: actor photo job (phase 1 host side).

pub mod job;
mod lookup;
mod progress;
mod sources;

use super::{
    LibraryService, fold_facet_query,
    ports::{ActorPhotoRef, PhotoSources},
};
use mypikpak_domain::{error::DomainError, limits::ACTOR_PHOTO_BATCH_ACTORS};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::{mpsc::UnboundedSender, watch};

fn folded_name_variants(name: &str) -> Vec<String> {
    let mut out = vec![fold_facet_query(name)];
    if let Some(cut) = name.find(['（', '(']) {
        let prefix = name[..cut].trim();
        if !prefix.is_empty() {
            let folded = fold_facet_query(prefix);
            if !out.contains(&folded) {
                out.push(folded);
            }
        }
    }
    out
}

/// APH-R4 / LC-98: full folded names, or the part before a bracket on either side.
pub fn name_matches(actor: &str, source: &str) -> bool {
    let left = folded_name_variants(actor);
    let right = folded_name_variants(source);
    left.iter()
        .any(|one| right.iter().any(|other| one == other))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorPhotoRunState {
    Running,
    Done,
    Stopped,
    Failed,
}

impl ActorPhotoRunState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorPhotoChange {
    pub entity_id: i64,
    pub photo_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorPhotoProgress {
    pub session_id: String,
    pub job_id: String,
    pub done: u64,
    pub total: u64,
    pub found: u64,
    pub later: u64,
    pub remaining: u64,
    pub javdb_closed: bool,
    pub state: ActorPhotoRunState,
    pub changed: Vec<ActorPhotoChange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorPhotoStart {
    pub job_id: String,
    pub total: u64,
}

struct ActiveJob {
    epoch: u64,
    job_id: String,
    request_id: String,
    cancel: watch::Sender<bool>,
    total: u64,
}

#[derive(Default)]
struct PhotoJobsInner {
    active: HashMap<String, ActiveJob>,
    /// APH-R7: same request id answers the same job also after its end.
    remembered: HashMap<(String, u64, String), (String, u64)>,
}

pub struct PhotoJobs {
    sources: Arc<dyn PhotoSources>,
    inner: Mutex<PhotoJobsInner>,
}

pub(crate) struct StartedPhotoJob {
    pub job_id: String,
    pub total: u64,
    pub cancel: Option<watch::Receiver<bool>>,
}

impl PhotoJobs {
    pub fn new(sources: Arc<dyn PhotoSources>) -> Self {
        Self {
            sources,
            inner: Mutex::new(PhotoJobsInner::default()),
        }
    }

    fn begin(
        &self,
        session_id: &str,
        epoch: u64,
        request_id: &str,
        total: u64,
        job_id: String,
    ) -> Result<StartedPhotoJob, DomainError> {
        let mut inner = crate::shared::sync::lock(&self.inner);
        // F-10: only the current session/epoch needs remembered answers.
        inner
            .remembered
            .retain(|(remembered_session, remembered_epoch, _), _| {
                remembered_session == session_id && *remembered_epoch == epoch
            });
        if let Some(active) = inner.active.get(session_id) {
            if active.epoch == epoch {
                if active.request_id == request_id {
                    return Ok(StartedPhotoJob {
                        job_id: active.job_id.clone(),
                        total: active.total,
                        cancel: None,
                    });
                }
                return Err(DomainError::RequestConflict);
            }
            // A new account epoch ends the old run; it gets a new job.
            active.cancel.send_replace(true);
            inner.active.remove(session_id);
        }
        let key = (session_id.to_owned(), epoch, request_id.to_owned());
        if let Some((remembered_job, remembered_total)) = inner.remembered.get(&key) {
            return Ok(StartedPhotoJob {
                job_id: remembered_job.clone(),
                total: *remembered_total,
                cancel: None,
            });
        }
        let (cancel, receiver) = watch::channel(false);
        inner.active.insert(
            session_id.to_owned(),
            ActiveJob {
                epoch,
                job_id: job_id.clone(),
                request_id: request_id.to_owned(),
                cancel,
                total,
            },
        );
        inner.remembered.insert(key, (job_id.clone(), total));
        Ok(StartedPhotoJob {
            job_id,
            total,
            cancel: Some(receiver),
        })
    }

    // reuse-ignore: actor photo job slot release (APH-R7); unrelated to cloud preview finish
    fn finish(&self, session_id: &str, job_id: &str) {
        let mut inner = crate::shared::sync::lock(&self.inner);
        if inner
            .active
            .get(session_id)
            .is_some_and(|active| active.job_id == job_id)
        {
            inner.active.remove(session_id);
        }
    }

    // reuse-ignore: actor photo job cancel signal (APH-R7); unrelated to close-guard cancel
    fn cancel(&self, session_id: &str, job_id: &str) {
        let inner = crate::shared::sync::lock(&self.inner);
        if let Some(active) = inner
            .active
            .get(session_id)
            .filter(|active| active.job_id == job_id)
        {
            active.cancel.send_replace(true);
        }
    }

    fn cancel_all(&self) {
        let inner = crate::shared::sync::lock(&self.inner);
        for active in inner.active.values() {
            active.cancel.send_replace(true);
        }
    }
}

impl LibraryService {
    /// APH-R2/R7: attach the photo job runner (called from install_scrape).
    pub fn attach_photo_jobs(&self, jobs: Arc<PhotoJobs>) {
        let _ = self.photo_jobs.set(jobs);
    }

    fn photo_jobs(&self) -> Result<Arc<PhotoJobs>, DomainError> {
        self.photo_jobs
            .get()
            .cloned()
            .ok_or(DomainError::UnsupportedCapability)
    }

    /// APH-R7: start one run per session; the button starts it explicitly.
    // reuse-ignore: actor-photo job start (APH-R7); distinct from the scrape preview job start
    pub fn actor_photos_start(
        self: &Arc<Self>,
        expected: &str,
        request_id: &str,
        events: UnboundedSender<ActorPhotoProgress>,
    ) -> Result<ActorPhotoStart, DomainError> {
        if request_id.trim().is_empty() || request_id.len() > 128 {
            return Err(DomainError::InvalidInput);
        }
        let jobs = self.photo_jobs()?;
        let (epoch, account) = self.account_epoch(expected)?;
        let now = self.store.now_ms();
        let missing = self.store.missing_photo_count(&account, now)?;
        self.refence(expected, epoch, &account)?;
        let total = missing.min(ACTOR_PHOTO_BATCH_ACTORS as u64);
        let job_id = format!(
            "photos:{}",
            crate::shared::ids::new_id(
                format!("photos:{expected}:{epoch}:{request_id}").as_bytes(),
            )
        );
        let started = jobs.begin(expected, epoch, request_id, total, job_id)?;
        if let Some(cancel) = started.cancel.clone() {
            let run = job::PhotoRun {
                session_id: expected.to_owned(),
                epoch,
                account: account.clone(),
                job_id: started.job_id.clone(),
                total: started.total,
                cancel,
                sources: jobs.source_slot(),
                store: self.store.clone(),
                session: self.session.clone(),
                events,
            };
            let jobs_for_finish = jobs.clone();
            let session_id = expected.to_owned();
            let job_id = started.job_id.clone();
            self.tasks.spawn(
                "library.actor-photos",
                crate::shared::tasks::TaskScope::Global,
                async move {
                    let _ = job::run(run).await;
                    jobs_for_finish.finish(&session_id, &job_id);
                },
            );
        }
        Ok(ActorPhotoStart {
            job_id: started.job_id,
            total: started.total,
        })
    }

    /// APH-R7: stop the current run within its current request.
    pub fn actor_photos_cancel(&self, expected: &str, job_id: &str) -> Result<(), DomainError> {
        self.account_epoch(expected)?;
        let jobs = self.photo_jobs()?;
        jobs.cancel(expected, job_id);
        Ok(())
    }

    /// The window closed or the session changed: end every active run.
    pub fn cancel_all_actor_photos(&self) {
        if let Some(jobs) = self.photo_jobs.get() {
            jobs.cancel_all();
        }
    }

    /// APH-R1 / F-07: stored photo addresses for the visible actor ids (at
    /// most 100), without reading the picture bytes.
    pub fn actor_photo_urls(
        &self,
        expected: &str,
        entity_ids: &[i64],
    ) -> Result<Vec<ActorPhotoRef>, DomainError> {
        if entity_ids.is_empty()
            || entity_ids.len() > mypikpak_domain::limits::ACTOR_PHOTO_URL_BATCH
            || entity_ids.iter().any(|id| *id <= 0)
        {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let rows = self.store.actor_photo_refs(&account, entity_ids)?;
        self.refence(expected, epoch, &account)?;
        let mut by_id: HashMap<i64, ActorPhotoRef> =
            rows.into_iter().map(|row| (row.entity_id, row)).collect();
        Ok(entity_ids
            .iter()
            .filter_map(|id| by_id.remove(id))
            .collect())
    }

    /// F-07: bytes of one stored `ok` photo for the protocol handler.
    pub fn actor_photo_bytes(
        &self,
        expected: &str,
        entity_id: i64,
        photo_at: i64,
    ) -> Result<Option<Vec<u8>>, DomainError> {
        if entity_id <= 0 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let rows = self.store.actor_photos(&account, &[entity_id])?;
        self.refence(expected, epoch, &account)?;
        Ok(rows
            .into_iter()
            .find(|row| row.entity_id == entity_id && row.photo_at == photo_at)
            .map(|row| row.image))
    }
}

impl PhotoJobs {
    pub(crate) fn source_slot(&self) -> Arc<dyn PhotoSources> {
        Arc::clone(&self.sources)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{
        CodeKind,
        ports::{LibraryFuture, PhotoActor, WorkPhotos},
    };

    struct NoSources;

    impl PhotoSources for NoSources {
        fn work_photos<'a>(
            &'a self,
            _: &'a str,
            _: Option<CodeKind>,
        ) -> LibraryFuture<'a, WorkPhotos> {
            Box::pin(async { Ok(WorkPhotos::default()) })
        }

        fn dmm_photo_of<'a>(&'a self, _: &'a str) -> LibraryFuture<'a, Option<PhotoActor>> {
            Box::pin(async { Ok(None) })
        }

        fn fetch<'a>(&'a self, _: &'a str) -> LibraryFuture<'a, Vec<u8>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    #[test]
    fn aph_r7_begin_forgets_remembered_answers_of_older_epochs() {
        let jobs = PhotoJobs::new(Arc::new(NoSources));
        let first = jobs.begin("s1", 1, "r1", 1, "job-1".into()).unwrap();
        assert_eq!(first.job_id, "job-1");
        assert!(first.cancel.is_some());
        let repeated = jobs.begin("s1", 1, "r1", 1, "job-2".into()).unwrap();
        assert_eq!(repeated.job_id, "job-1");
        assert!(repeated.cancel.is_none());
        let next = jobs.begin("s1", 2, "r1", 1, "job-3".into()).unwrap();
        assert_eq!(next.job_id, "job-3");
        let remembered = || {
            let inner = crate::shared::sync::lock(&jobs.inner);
            inner.remembered.keys().cloned().collect::<Vec<_>>()
        };
        assert_eq!(remembered(), [("s1".to_owned(), 2, "r1".to_owned())]);
        // Every login makes a new session id; the epoch may be the same.
        jobs.finish("s1", "job-3");
        let login = jobs.begin("s2", 2, "r1", 1, "job-4".into()).unwrap();
        assert_eq!(login.job_id, "job-4");
        assert_eq!(remembered(), [("s2".to_owned(), 2, "r1".to_owned())]);
    }
}

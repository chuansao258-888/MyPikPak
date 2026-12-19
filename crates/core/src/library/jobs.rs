use super::{
    LibraryService,
    scrape::{queue::Sources, throttle::ThrottledHttp},
};
use mypikpak_domain::{error::DomainError, library::*};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::{mpsc::UnboundedSender, watch};

struct Job {
    session: String,
    epoch: u64,
    id: String,
    _cancel: watch::Sender<()>,
    results: HashMap<String, ScrapeOutcome>,
}
#[derive(Default)]
pub(super) struct Jobs(Mutex<Option<Job>>);
impl Jobs {
    fn start(&self, s: &str, epoch: u64, id: &str) -> Result<watch::Receiver<()>, DomainError> {
        let mut slot = crate::shared::sync::lock(&self.0);
        if slot
            .as_ref()
            .is_some_and(|j| j.session == s && j.epoch == epoch)
        {
            return Err(DomainError::RequestConflict);
        }
        let (tx, rx) = watch::channel(());
        *slot = Some(Job {
            session: s.into(),
            epoch,
            id: id.into(),
            _cancel: tx,
            results: HashMap::new(),
        });
        Ok(rx)
    }
    fn access<T>(
        &self,
        s: &str,
        id: &str,
        f: impl FnOnce(&mut Job) -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        let mut slot = crate::shared::sync::lock(&self.0);
        f(slot
            .as_mut()
            .filter(|j| j.session == s && j.id == id)
            .ok_or(DomainError::OperationNotFound)?)
    }
    pub(super) fn take(
        &self,
        s: &str,
        id: &str,
        folders: &[String],
    ) -> Result<Vec<ScrapeCandidate>, DomainError> {
        self.access(s, id, |j| {
            let mut hits = vec![];
            for folder in folders {
                let Some(ScrapeOutcome::Matched(hit)) = j.results.get(folder) else {
                    return Err(DomainError::InvalidInput);
                };
                hits.push(hit.as_ref().clone());
            }
            for folder in folders {
                j.results.remove(folder);
            }
            Ok(hits)
        })
    }
    fn drop_job(&self, s: &str, id: &str) {
        let mut slot = crate::shared::sync::lock(&self.0);
        if slot.as_ref().is_some_and(|j| j.session == s && j.id == id) {
            *slot = None;
        }
    }
}
pub struct PreviewQueue {
    pub sources: Sources,
    pub http: Arc<ThrottledHttp>,
}
/// FB-05: per-item stage of a scrape preview (metadata lookup -> cover match).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrapeStage {
    Metadata,
    Cover,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrapeStageEvent {
    pub session_id: String,
    pub job_id: String,
    pub folder_id: String,
    pub stage: ScrapeStage,
}
impl LibraryService {
    pub fn preview(
        self: &Arc<Self>,
        expected: &str,
        folders: Vec<String>,
        queue: Arc<PreviewQueue>,
        events: UnboundedSender<ScrapeProgressEvent>,
    ) -> Result<String, DomainError> {
        self.preview_inner(expected, folders, queue, events, None)
    }
    /// FB-05: preview plus per-item stage progress events.
    pub fn preview_with_stage(
        self: &Arc<Self>,
        expected: &str,
        folders: Vec<String>,
        queue: Arc<PreviewQueue>,
        events: UnboundedSender<ScrapeProgressEvent>,
        stages: UnboundedSender<ScrapeStageEvent>,
    ) -> Result<String, DomainError> {
        self.preview_inner(expected, folders, queue, events, Some(stages))
    }
    // reuse-ignore: internal split of preview/preview_with_stage (optional stage channel)
    fn preview_inner(
        self: &Arc<Self>,
        expected: &str,
        folders: Vec<String>,
        queue: Arc<PreviewQueue>,
        events: UnboundedSender<ScrapeProgressEvent>,
        stages: Option<UnboundedSender<ScrapeStageEvent>>,
    ) -> Result<String, DomainError> {
        if folders.is_empty() || folders.len() > 500 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let id_seed = format!("preview:{expected}:{epoch}:{}", self.store.now_ms());
        let id = crate::shared::ids::new_id(id_seed.as_bytes());
        let mut stop = self.jobs.start(expected, epoch, &id)?;
        let mut changes = self.session.observe_commits();
        let s = expected.to_owned();
        let job = id.clone();
        let service = Arc::downgrade(self);
        let mut cancelled = stop.clone();
        self.tasks.spawn(
            "library.preview-watch",
            crate::shared::tasks::TaskScope::Global,
            async move {
                loop {
                    tokio::select! {
                        _ = cancelled.changed() => return,
                        event = changes.recv() => {
                            let Some(service) = service.upgrade() else { return };
                            if event.is_none() || !matches!(service.account_epoch(&s), Ok((e, _)) if e == epoch) {
                                service.jobs.drop_job(&s, &job);
                                return;
                            }
                        }
                    }
                }
            },
        );
        let service = Arc::downgrade(self);
        let job = id.clone();
        let s = expected.to_owned();
        let store = self.store.clone();
        let job_id = id.clone();
        let session = expected.to_owned();
        self.tasks.spawn(
            "library.preview-folders",
            crate::shared::tasks::TaskScope::Global,
            async move {
            queue.sources.covers.begin_run();
            for folder in folders {
                let on_stage = |stage: ScrapeStage| {
                    if let Some(tx) = &stages {
                        let _ = tx.send(ScrapeStageEvent {
                            session_id: session.clone(),
                            job_id: job_id.clone(),
                            folder_id: folder.clone(),
                            stage,
                        });
                    }
                };
                let outcome = tokio::select! {
                    biased;
                    _ = stop.changed() => return,
                    _ = events.closed() => {
                        if let Some(svc) = service.upgrade() {
                            svc.jobs.drop_job(&s, &job);
                        }
                        return;
                    },
                    result = queue.sources.preview_with_stage(queue.http.as_ref(), store.as_ref(), &account, &folder, &on_stage) => {
                        result.unwrap_or_else(|e| ScrapeOutcome::Failed(crate::transfers::stable_code(e).into()))
                    }
                };
                let Some(service) = service.upgrade() else {
                    return;
                };
                let sent = service
                    .session
                    .with_committed_account(&s, Some(epoch), |_, _| {
                        service.jobs.access(&s, &job, |j| {
                            j.results.insert(folder.clone(), outcome.clone());
                            events
                                .send(ScrapeProgressEvent {
                                    session_id: s.clone(),
                                    job_id: job.clone(),
                                    folder_id: folder,
                                    outcome,
                                })
                                .map_err(|_| DomainError::Cancelled)
                        })
                    });
                if sent.is_err() {
                    service.jobs.drop_job(&s, &job);
                    return;
                }
            }
            },
        );
        Ok(id)
    }
    pub fn choose(
        &self,
        expected: &str,
        job: &str,
        folder: &str,
        candidate: &str,
    ) -> Result<(), DomainError> {
        self.account_epoch(expected)?;
        self.jobs.access(expected, job, |j| {
            let Some(ScrapeOutcome::Ambiguous(options)) = j.results.get(folder) else {
                return Err(DomainError::InvalidInput);
            };
            let selected = options
                .iter()
                .find(|v| v.candidate_id == candidate)
                .ok_or(DomainError::InvalidInput)?
                .clone();
            j.results
                .insert(folder.into(), ScrapeOutcome::Matched(Box::new(selected)));
            Ok(())
        })
    }
    pub fn cancel(&self, expected: &str, job: &str) {
        self.jobs.drop_job(expected, job);
    }
}

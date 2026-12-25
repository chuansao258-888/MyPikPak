use super::{
    LibraryService,
    scrape::{queue::Sources, throttle::ThrottledHttp},
};
use mypikpak_domain::{error::DomainError, library::*};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use tokio::sync::{
    mpsc::{UnboundedSender, unbounded_channel},
    watch,
};

use crate::limits::LIBRARY_SCRAPE_MAX_FOLDERS;

struct Job {
    session: String,
    epoch: u64,
    id: String,
    _cancel: watch::Sender<()>,
    batches: UnboundedSender<Vec<String>>,
    pending: usize,
    results: HashMap<String, ScrapeOutcome>,
}
#[derive(Default)]
pub(super) struct Jobs(Mutex<Option<Job>>);
impl Jobs {
    fn start(
        &self,
        s: &str,
        epoch: u64,
        id: &str,
        batches: UnboundedSender<Vec<String>>,
        pending: usize,
    ) -> Result<watch::Receiver<()>, DomainError> {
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
            batches,
            pending,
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
        let mut slot = crate::shared::sync::lock(&self.0);
        let j = slot
            .as_mut()
            .filter(|job| job.session == s && job.id == id)
            .ok_or(DomainError::OperationNotFound)?;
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
        if j.pending == 0 && j.results.is_empty() {
            *slot = None;
        }
        Ok(hits)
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
    pub fn preview_is_open(&self, expected: &str, job: &str) -> bool {
        self.jobs.access(expected, job, |_| Ok(())).is_ok()
    }

    pub fn retry_preview(
        &self,
        expected: &str,
        job: &str,
        folders: Vec<String>,
    ) -> Result<(), DomainError> {
        validate_preview_folders(&folders)?;
        self.session
            .with_committed_account(expected, None, |epoch, _| {
                self.jobs.access(expected, job, |active| {
                    if active.epoch != epoch || active.batches.is_closed() {
                        return Err(DomainError::OperationNotFound);
                    }
                    if folders.iter().any(|id| {
                        !matches!(
                            active.results.get(id),
                            Some(ScrapeOutcome::Failed(_) | ScrapeOutcome::NotFound)
                        )
                    }) {
                        return Err(DomainError::InvalidInput);
                    }
                    active
                        .batches
                        .send(folders.clone())
                        .map_err(|_| DomainError::OperationNotFound)?;
                    for id in &folders {
                        active.results.remove(id);
                    }
                    active.pending += folders.len();
                    Ok(())
                })
            })
    }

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
        validate_preview_folders(&folders)?;
        let (epoch, account) = self.account_epoch(expected)?;
        let id_seed = format!("preview:{expected}:{epoch}:{}", self.store.now_ms());
        let id = crate::shared::ids::new_id(id_seed.as_bytes());
        let pending = folders.len();
        let (batches, mut queued) = unbounded_channel();
        batches.send(folders).map_err(|_| DomainError::Cancelled)?;
        let mut stop = self.jobs.start(expected, epoch, &id, batches, pending)?;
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
        self.tasks.spawn(
            "library.preview-folders",
            crate::shared::tasks::TaskScope::Global,
            async move {
                loop {
                    let folders = tokio::select! {
                        biased;
                        _ = stop.changed() => return,
                        _ = events.closed() => {
                            if let Some(svc) = service.upgrade() {
                                svc.jobs.drop_job(&s, &job);
                            }
                            return;
                        },
                        Some(folders) = queued.recv() => folders,
                        else => return,
                    };
                    queue.sources.covers.begin_run();
                    for folder in folders {
                        let on_stage = |stage: ScrapeStage| {
                            if let Some(tx) = &stages {
                                let _ = tx.send(ScrapeStageEvent {
                                    session_id: s.clone(),
                                    job_id: job.clone(),
                                    folder_id: folder.clone(),
                                    stage,
                                });
                            }
                        };
                        let result = tokio::select! {
                            biased;
                            _ = stop.changed() => return,
                            _ = events.closed() => {
                                if let Some(svc) = service.upgrade() {
                                    svc.jobs.drop_job(&s, &job);
                                }
                                return;
                            },
                            result = queue.sources.preview_with_stage(queue.http.as_ref(), store.as_ref(), &account, &folder, &on_stage) => result,
                        };
                        let refused_by = match &result {
                            Err(DomainError::ScrapeSourceUnavailable) => {
                                queue.sources.refusing_source()
                            }
                            _ => None,
                        };
                        let outcome = result.unwrap_or_else(|e| {
                            ScrapeOutcome::Failed(crate::transfers::stable_code(e).into())
                        });
                        let Some(service) = service.upgrade() else {
                            return;
                        };
                        let sent = service
                            .session
                            .with_committed_account(&s, Some(epoch), |_, _| {
                                service.jobs.access(&s, &job, |j| {
                                    j.pending -= 1;
                                    j.results.insert(folder.clone(), outcome.clone());
                                    events
                                        .send(ScrapeProgressEvent {
                                            session_id: s.clone(),
                                            job_id: job.clone(),
                                            folder_id: folder,
                                            outcome,
                                            refused_by,
                                        })
                                        .map_err(|_| DomainError::Cancelled)
                                })
                            });
                        if sent.is_err() {
                            service.jobs.drop_job(&s, &job);
                            return;
                        }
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

fn validate_preview_folders(folders: &[String]) -> Result<(), DomainError> {
    if folders.is_empty()
        || folders.len() > LIBRARY_SCRAPE_MAX_FOLDERS
        || folders.iter().any(|id| id.trim().is_empty())
        || folders.iter().collect::<HashSet<_>>().len() != folders.len()
    {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

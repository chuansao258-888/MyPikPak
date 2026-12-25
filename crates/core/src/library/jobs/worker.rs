use super::{
    events::ScrapeDetail,
    preview::PreviewQueue,
    state::{Attempt, Job},
};
use crate::{
    library::{
        LibraryService, LibraryStore, ScrapeStage,
        scrape::{
            admission,
            memory::AnswerMemory,
            queue::{FolderLookup, FolderPreview},
        },
    },
    limits::LIBRARY_SCRAPE_MAX_FOLDERS,
};
use mypikpak_domain::{
    error::DomainError,
    library::{ScrapeCandidate, ScrapeOutcome},
};
use std::sync::{Arc, Weak};
use tokio::sync::{mpsc::UnboundedReceiver, watch};

pub(super) struct Worker {
    pub(super) service: Weak<LibraryService>,
    pub(super) session: String,
    pub(super) job: String,
    pub(super) epoch: u64,
    pub(super) account: String,
    pub(super) store: Arc<dyn LibraryStore>,
    pub(super) queue: Arc<PreviewQueue>,
    pub(super) memory: Arc<AnswerMemory>,
}

impl Worker {
    pub(super) async fn run(
        self,
        folders: Vec<String>,
        mut stop: watch::Receiver<()>,
        mut queued: UnboundedReceiver<Arc<[Attempt]>>,
    ) {
        let run = async {
            let initial: Vec<_> = folders
                .into_iter()
                .map(|folder| Attempt { folder, number: 1 })
                .collect();
            self.queue.sources.covers.begin_run();
            for portion in initial.chunks(LIBRARY_SCRAPE_MAX_FOLDERS) {
                self.portion(portion, Some(&self.memory)).await;
                while let Ok(retry) = queued.try_recv() {
                    self.retry(&retry).await;
                }
            }
            while let Some(retry) = queued.recv().await {
                self.retry(&retry).await;
            }
        };
        tokio::select! {
            biased;
            _ = stop.changed() => {},
            _ = run => {},
        }
    }

    async fn retry(&self, attempts: &[Attempt]) {
        self.queue.sources.covers.begin_run();
        for portion in attempts.chunks(LIBRARY_SCRAPE_MAX_FOLDERS) {
            self.portion(portion, None).await;
        }
    }

    async fn portion(&self, portion: &[Attempt], memory: Option<&AnswerMemory>) {
        let folders: Vec<String> = portion.iter().map(|a| a.folder.clone()).collect();
        let store = Arc::clone(&self.store);
        let account = self.account.clone();
        let works = crate::shared::store_call::store_call(move || {
            Ok(folders
                .into_iter()
                .map(|folder| FolderLookup::read(store.as_ref(), &account, &folder))
                .collect::<Vec<_>>())
        })
        .await;
        let works = match works {
            Ok(works) => works,
            Err(error) => portion.iter().map(|_| Err(error)).collect(),
        };
        let mut ready = Vec::with_capacity(portion.len());
        for (attempt, work) in portion.iter().zip(works) {
            let route = work
                .as_ref()
                .ok()
                .and_then(|work| self.queue.sources.route(work));
            ready.push((route, (attempt, work)));
        }
        admission::run(ready, |(attempt, work), primary| {
            self.run_attempt(attempt, work, primary, memory)
        })
        .await;
    }

    fn with_job(&self, f: impl FnOnce(&mut Job)) -> Result<(), DomainError> {
        let service = self.service.upgrade().ok_or(DomainError::Cancelled)?;
        service.with_preview_job(&self.session, Some(self.epoch), Some(&self.job), |job| {
            f(job);
            Ok(())
        })
    }

    // reuse-ignore: the job worker owns attempts and events and calls the queue for lookup.
    async fn run_attempt(
        &self,
        attempt: &Attempt,
        work: Result<FolderLookup, DomainError>,
        primary: admission::Primary,
        memory: Option<&AnswerMemory>,
    ) {
        if self.with_job(|_| {}).is_err() {
            return;
        }
        let folder = &attempt.folder;
        let on_stage = |stage: ScrapeStage, hit: Option<&ScrapeCandidate>| {
            let _ = self.with_job(|job| {
                job.stage(folder, attempt.number, stage, hit.map(ScrapeDetail::from))
            });
        };
        let result = match work {
            Ok(lookup) => {
                let work = FolderPreview {
                    store: self.store.as_ref(),
                    account: &self.account,
                    folder,
                    lookup,
                };
                self.queue
                    .sources
                    .preview_admitted(self.queue.http.as_ref(), work, memory, primary, &on_stage)
                    .await
            }
            Err(error) => Err(error),
        };
        let refused_by = match &result {
            Err(DomainError::ScrapeSourceUnavailable) => self.queue.sources.refusing_source(),
            _ => None,
        };
        let outcome = result.unwrap_or_else(|error| {
            ScrapeOutcome::Failed(crate::transfers::stable_code(error).into())
        });
        let _ = self.with_job(|job| job.finish(folder, attempt.number, outcome, refused_by));
    }
}

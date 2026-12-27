use super::{
    events::ScrapeDetail,
    preview::PreviewQueue,
    state::{Attempt, AttemptWork, Job, ReadBatch, ReadKind},
};
use crate::library::{
    LibraryService, LibraryStore, ScrapeStage,
    ports::Site,
    scrape::{
        admission::{self, Pump},
        memory::AnswerMemory,
        queue::{FolderLookup, FolderPreview},
    },
};
use mypikpak_domain::{
    error::DomainError,
    library::{ScrapeCandidate, ScrapeOutcome, ScrapeSourceKind},
};
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Weak},
    task::{Context, Poll},
};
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

struct WorkerPump<'a> {
    worker: &'a Worker,
    wake: UnboundedReceiver<()>,
    reads: Vec<ReadTask>,
    closed: bool,
}

struct ReadTask {
    future: Pin<Box<dyn Future<Output = ReadDone> + Send>>,
}

struct ReadDone {
    kind: ReadKind,
    attempts: Vec<Attempt>,
    results: Vec<Result<FolderLookup, DomainError>>,
}

impl Pump for WorkerPump<'_> {
    // reuse-ignore: scrape admission read/wake pump, not the transfer engine pump.
    fn pump(&mut self, cx: &mut Context<'_>) -> bool {
        let mut progressed = false;
        loop {
            match self.wake.poll_recv(cx) {
                Poll::Ready(Some(())) => progressed = true,
                Poll::Ready(None) => {
                    self.closed = true;
                    break;
                }
                Poll::Pending => break,
            }
        }
        let mut index = 0;
        while index < self.reads.len() {
            match self.reads[index].future.as_mut().poll(cx) {
                Poll::Pending => index += 1,
                Poll::Ready(done) => {
                    self.reads.remove(index);
                    self.worker.attach_read(done);
                    progressed = true;
                }
            }
        }
        if let Some(batch) = self.worker.next_read() {
            let future = self.worker.read_queue_batch(batch);
            self.reads.push(ReadTask { future });
            progressed = true;
        }
        progressed
    }

    // reuse-ignore: pump reports whether its wake channel closed; unrelated to other closed helpers.
    fn closed(&self) -> bool {
        self.closed
    }
}

impl Worker {
    // reuse-ignore: runs one worker until it is stopped, through run_pull; not a second pull loop
    pub(super) async fn run(self, mut stop: watch::Receiver<()>, wake: UnboundedReceiver<()>) {
        let run = async {
            self.queue.sources.covers.begin_run();
            let mut pump = WorkerPump {
                worker: &self,
                wake,
                reads: Vec::new(),
                closed: false,
            };
            let mut next = |busy: &[Option<Site>]| self.next_ready(busy);
            let worker = &self;
            let start = |work: AttemptWork, primary: admission::Primary| {
                let memory = worker.memory.as_ref();
                async move {
                    let AttemptWork { attempt, work } = work;
                    worker
                        .run_attempt(&attempt, work, primary, Some(memory))
                        .await;
                }
            };
            admission::run_pull(&mut pump, &mut next, start).await;
        };
        tokio::select! {
            biased;
            _ = stop.changed() => {},
            _ = run => {},
        }
    }

    fn next_ready(&self, busy: &[Option<Site>]) -> Option<(Option<Site>, AttemptWork)> {
        let service = self.service.upgrade()?;
        let admitted = service
            .with_preview_job(&self.session, Some(self.epoch), Some(&self.job), |job| {
                Ok(job.admit_next(busy))
            })
            .ok()
            .flatten()?;
        Some((
            admitted.route,
            AttemptWork {
                attempt: admitted.attempt,
                work: admitted.work,
            },
        ))
    }

    fn next_read(&self) -> Option<ReadBatch> {
        let service = self.service.upgrade()?;
        service
            .with_preview_job(&self.session, Some(self.epoch), Some(&self.job), |job| {
                Ok(job.take_read_batch())
            })
            .ok()
            .flatten()
    }

    fn read_queue_batch(&self, batch: ReadBatch) -> Pin<Box<dyn Future<Output = ReadDone> + Send>> {
        let (kind, attempts) = match batch {
            ReadBatch::Front(attempt) => (ReadKind::Front, vec![attempt]),
            ReadBatch::Back(attempts) => (ReadKind::Back, attempts),
        };
        let folders: Vec<String> = attempts
            .iter()
            .map(|attempt| attempt.folder.clone())
            .collect();
        let count = attempts.len();
        let store = Arc::clone(&self.store);
        let account = self.account.clone();
        Box::pin(async move {
            let works = crate::shared::store_call::store_call(move || {
                Ok(folders
                    .into_iter()
                    .map(|folder| FolderLookup::read(store.as_ref(), &account, &folder))
                    .collect::<Vec<_>>())
            })
            .await;
            let results = match works {
                Ok(works) => works,
                Err(error) => (0..count).map(|_| Err(error)).collect(),
            };
            ReadDone {
                kind,
                attempts,
                results,
            }
        })
    }

    fn attach_read(&self, done: ReadDone) {
        let ReadDone {
            kind,
            attempts,
            results,
        } = done;
        for (attempt, result) in attempts.into_iter().zip(results) {
            let route = result
                .as_ref()
                .ok()
                .and_then(|work| self.queue.sources.route(work));
            let _ = self.with_job(|job| {
                job.complete_read(&attempt.folder, attempt.number, route, result, kind);
            });
        }
    }

    fn with_job<T>(&self, f: impl FnOnce(&mut Job) -> T) -> Result<T, DomainError> {
        let service = self.service.upgrade().ok_or(DomainError::Cancelled)?;
        service.with_preview_job(&self.session, Some(self.epoch), Some(&self.job), |job| {
            Ok(f(job))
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
                let reuse_memory = attempt.number == crate::limits::SCRAPE_FIRST_ATTEMPT;
                self.queue
                    .sources
                    .preview_admitted(
                        self.queue.http.as_ref(),
                        work,
                        memory,
                        reuse_memory,
                        primary,
                        &on_stage,
                    )
                    .await
            }
            Err(error) => Err(error),
        };
        let refused_by = refused_by(&result, || self.queue.sources.refusing_source());
        let outcome = result.unwrap_or_else(|error| {
            ScrapeOutcome::Failed(crate::transfers::stable_code(error).into())
        });
        let retry_after_ms = if matches!(
            refused_by,
            Some(mypikpak_domain::library::ScrapeSourceKind::JavDb)
        ) {
            self.queue.sources.primary.retry_after_ms()
        } else {
            None
        };
        let _ = self.with_job(|job| {
            job.finish_with_retry(folder, attempt.number, outcome, refused_by, retry_after_ms)
        });
    }
}

fn refused_by(
    result: &Result<ScrapeOutcome, DomainError>,
    refusing_source: impl FnOnce() -> Option<ScrapeSourceKind>,
) -> Option<ScrapeSourceKind> {
    match result {
        Err(DomainError::ScrapeCheckRequired) => Some(ScrapeSourceKind::JavLibrary),
        Err(DomainError::ScrapeSourceUnavailable) => refusing_source(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::{Job, Sink};
    use super::*;
    use crate::library::ScrapeJobEvent;

    #[test]
    fn sbr_r8_the_row_names_javlibrary() {
        let result = Err::<ScrapeOutcome, DomainError>(DomainError::ScrapeCheckRequired);
        let refused = refused_by(&result, || panic!("a check is not a closed JavDB door"));
        assert_eq!(refused, Some(ScrapeSourceKind::JavLibrary));

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let (mut job, _, _) = Job::new("session", 1, "job", &["folder".into()], Sink::Ordered(tx));
        let outcome = ScrapeOutcome::Failed(
            crate::transfers::stable_code(DomainError::ScrapeCheckRequired).into(),
        );
        job.finish_with_retry("folder", 1, outcome, refused, None);
        let ScrapeJobEvent::Outcome(row) = rx.try_recv().unwrap() else {
            panic!("expected an outcome row");
        };
        assert_eq!(row.refused_by, Some(ScrapeSourceKind::JavLibrary));
        assert_eq!(row.retry_after_ms, None);
    }
}

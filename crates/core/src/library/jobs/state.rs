use super::events::*;
use crate::{
    library::scrape::memory::AnswerMemory, limits::LIBRARY_SCRAPE_MAX_FOLDERS, shared::sync::lock,
};
use mypikpak_domain::{error::DomainError, library::*};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::{
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    watch,
};

pub(super) enum Sink {
    Ordered(UnboundedSender<ScrapeJobEvent>),
    Progress(UnboundedSender<ScrapeProgressEvent>),
}

impl Sink {
    fn send(&self, event: ScrapeJobEvent, chosen: bool) {
        match (self, event) {
            (Self::Ordered(tx), event) => {
                let _ = tx.send(event);
            }
            (Self::Progress(tx), ScrapeJobEvent::Outcome(event)) if !chosen => {
                let _ = tx.send(event);
            }
            _ => {}
        }
    }
}

pub(super) struct Attempt {
    pub(super) folder: String,
    pub(super) number: u32,
}

struct Row {
    attempt: u32,
    stage: Option<ScrapeStage>,
    outcome: Option<ScrapeProgressEvent>,
    written: bool,
}

/// Number of the look-up a row starts with; 「重试」 counts on from here.
const FIRST_ATTEMPT: u32 = 1;

impl Default for Row {
    fn default() -> Self {
        Self {
            attempt: FIRST_ATTEMPT,
            stage: None,
            outcome: None,
            written: false,
        }
    }
}

impl Row {
    fn pending(&self) -> bool {
        !self.written && self.outcome.is_none()
    }
}

pub(super) struct Job {
    session: String,
    pub(super) epoch: u64,
    id: String,
    _cancel: watch::Sender<()>,
    retries: UnboundedSender<Arc<[Attempt]>>,
    sink: Sink,
    rows: HashMap<String, Row>,
    order: Vec<String>,
}

impl Job {
    pub(super) fn new(
        session: &str,
        epoch: u64,
        id: &str,
        folders: &[String],
        sink: Sink,
    ) -> (Self, watch::Receiver<()>, UnboundedReceiver<Arc<[Attempt]>>) {
        let (cancel, stop) = watch::channel(());
        let (retries, queued) = unbounded_channel();
        (
            Self {
                session: session.into(),
                epoch,
                id: id.into(),
                _cancel: cancel,
                retries,
                sink,
                rows: folders
                    .iter()
                    .map(|folder| (folder.clone(), Row::default()))
                    .collect(),
                order: Vec::with_capacity(folders.len()),
            },
            stop,
            queued,
        )
    }

    fn active_row(&mut self, folder: &str, attempt: u32) -> Option<&mut Row> {
        self.rows
            .get_mut(folder)
            .filter(|row| row.attempt == attempt && row.pending())
    }

    pub(super) fn stage(
        &mut self,
        folder: &str,
        attempt: u32,
        stage: ScrapeStage,
        detail: Option<ScrapeDetail>,
    ) {
        let Some(row) = self.active_row(folder, attempt) else {
            return;
        };
        if !matches!(
            (row.stage, stage),
            (None, ScrapeStage::Metadata) | (Some(ScrapeStage::Metadata), ScrapeStage::Cover)
        ) {
            return;
        }
        row.stage = Some(stage);
        self.sink.send(
            ScrapeJobEvent::Stage(ScrapeStageEvent {
                session_id: self.session.clone(),
                job_id: self.id.clone(),
                folder_id: folder.into(),
                attempt,
                stage,
                detail,
            }),
            false,
        );
    }

    pub(super) fn finish(
        &mut self,
        folder: &str,
        attempt: u32,
        outcome: ScrapeOutcome,
        refused_by: Option<ScrapeSourceKind>,
    ) {
        self.publish(folder, attempt, outcome, refused_by, false);
    }

    fn publish(
        &mut self,
        folder: &str,
        attempt: u32,
        outcome: ScrapeOutcome,
        refused_by: Option<ScrapeSourceKind>,
        chosen: bool,
    ) {
        let event = ScrapeProgressEvent {
            session_id: self.session.clone(),
            job_id: self.id.clone(),
            folder_id: folder.into(),
            attempt,
            outcome,
            refused_by,
        };
        let Some(row) = self.active_row(folder, attempt) else {
            return;
        };
        row.outcome = Some(event.clone());
        if attempt == FIRST_ATTEMPT {
            self.order.push(folder.into());
        }
        self.sink.send(ScrapeJobEvent::Outcome(event), chosen);
    }

    pub(super) fn retry(&mut self, folders: &[String]) -> Result<(), DomainError> {
        let attempts: Vec<_> = folders
            .iter()
            .map(|folder| {
                let row = self.rows.get(folder).ok_or(DomainError::InvalidInput)?;
                if !matches!(
                    row.outcome.as_ref().map(|event| &event.outcome),
                    Some(ScrapeOutcome::Failed(_) | ScrapeOutcome::NotFound)
                ) {
                    return Err(DomainError::InvalidInput);
                }
                let number = row
                    .attempt
                    .checked_add(1)
                    .ok_or(DomainError::InvalidInput)?;
                Ok(Attempt {
                    folder: folder.clone(),
                    number,
                })
            })
            .collect::<Result<_, _>>()?;
        let attempts: Arc<[Attempt]> = attempts.into();
        self.retries
            .send(attempts.clone())
            .map_err(|_| DomainError::OperationNotFound)?;
        for attempt in attempts.iter() {
            if let Some(row) = self.rows.get_mut(&attempt.folder) {
                row.attempt = attempt.number;
                row.stage = None;
                row.outcome = None;
            }
        }
        Ok(())
    }

    pub(super) fn choose(&mut self, folder: &str, candidate: &str) -> Result<(), DomainError> {
        let row = self.rows.get_mut(folder).ok_or(DomainError::InvalidInput)?;
        let Some(ScrapeOutcome::Ambiguous(options)) =
            row.outcome.as_ref().map(|event| &event.outcome)
        else {
            return Err(DomainError::InvalidInput);
        };
        let picked = options
            .iter()
            .find(|hit| hit.candidate_id == candidate)
            .ok_or(DomainError::InvalidInput)?
            .clone();
        let attempt = row
            .attempt
            .checked_add(1)
            .ok_or(DomainError::InvalidInput)?;
        row.attempt = attempt;
        row.outcome = None;
        row.stage = None;
        self.publish(
            folder,
            attempt,
            ScrapeOutcome::Matched(Box::new(picked)),
            None,
            true,
        );
        Ok(())
    }

    pub(super) fn status(&self) -> ScrapeStatus {
        let mut status = ScrapeStatus {
            job_id: self.id.clone(),
            total: self.rows.len() as u32,
            done: 0,
            matched: 0,
            waiting: 0,
        };
        for row in self.rows.values() {
            if row.pending() {
                status.waiting += 1;
            } else {
                status.done += 1;
                if matches!(
                    row.outcome.as_ref().map(|event| &event.outcome),
                    Some(ScrapeOutcome::Matched(_))
                ) {
                    status.matched += 1;
                }
            }
        }
        status
    }

    pub(super) fn results(
        &self,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ScrapeResultsPage, DomainError> {
        let limit = limit as usize;
        if !(1..=LIBRARY_SCRAPE_MAX_FOLDERS).contains(&limit) {
            return Err(DomainError::InvalidInput);
        }
        let start = match cursor {
            None => 0,
            Some(cursor) => {
                let (job, position) = cursor.rsplit_once(':').ok_or(DomainError::InvalidInput)?;
                position
                    .parse::<usize>()
                    .ok()
                    .filter(|index| job == self.id && *index <= self.order.len())
                    .ok_or(DomainError::InvalidInput)?
            }
        };
        let mut rows = Vec::new();
        let mut next_cursor = None;
        for (index, folder) in self.order.iter().enumerate().skip(start) {
            let Some(event) = self.rows.get(folder).and_then(|row| row.outcome.as_ref()) else {
                continue;
            };
            if rows.len() == limit {
                next_cursor = Some(format!("{}:{index}", self.id));
                break;
            }
            rows.push(event.clone());
        }
        Ok(ScrapeResultsPage { rows, next_cursor })
    }
}

struct SessionMemory {
    epoch: u64,
    answers: Arc<AnswerMemory>,
    _stop: watch::Sender<()>,
}

#[derive(Default)]
struct State {
    job: Option<Job>,
    memory: Option<SessionMemory>,
}

pub(in crate::library) struct Started {
    pub(super) stop: watch::Receiver<()>,
    pub(super) queued: UnboundedReceiver<Arc<[Attempt]>>,
    pub(super) memory: Arc<AnswerMemory>,
    pub(super) watch_session: Option<watch::Receiver<()>>,
}

#[derive(Default)]
pub(in crate::library) struct Jobs(Mutex<State>);

impl Jobs {
    pub(super) fn start(
        &self,
        session: &str,
        epoch: u64,
        id: &str,
        folders: &[String],
        sink: Sink,
    ) -> Result<Started, DomainError> {
        let mut state = lock(&self.0);
        if state
            .job
            .as_ref()
            .is_some_and(|job| job.session == session && job.epoch == epoch)
        {
            return Err(DomainError::RequestConflict);
        }
        let (memory, watch_session) =
            match state.memory.as_ref().filter(|memory| memory.epoch == epoch) {
                Some(memory) => (memory.answers.clone(), None),
                None => {
                    let (tx, rx) = watch::channel(());
                    let answers = Arc::new(AnswerMemory::default());
                    state.memory = Some(SessionMemory {
                        epoch,
                        answers: answers.clone(),
                        _stop: tx,
                    });
                    (answers, Some(rx))
                }
            };
        let (job, stop, queued) = Job::new(session, epoch, id, folders, sink);
        state.job = Some(job);
        Ok(Started {
            stop,
            queued,
            memory,
            watch_session,
        })
    }

    pub(super) fn access<T>(
        &self,
        session: &str,
        epoch: u64,
        id: Option<&str>,
        f: impl FnOnce(&mut Job) -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        let mut state = lock(&self.0);
        f(state
            .job
            .as_mut()
            .filter(|job| {
                job.session == session && job.epoch == epoch && id.is_none_or(|id| job.id == id)
            })
            .ok_or(DomainError::OperationNotFound)?)
    }

    pub(in crate::library) fn matched(
        &self,
        session: &str,
        epoch: u64,
        id: &str,
        folders: &[String],
    ) -> Result<Vec<ScrapeCandidate>, DomainError> {
        self.access(session, epoch, Some(id), |job| {
            folders
                .iter()
                .map(|folder| {
                    let Some(ScrapeOutcome::Matched(hit)) = job
                        .rows
                        .get(folder)
                        .and_then(|row| row.outcome.as_ref())
                        .map(|event| &event.outcome)
                    else {
                        return Err(DomainError::InvalidInput);
                    };
                    Ok(hit.as_ref().clone())
                })
                .collect()
        })
    }

    pub(in crate::library) fn take(&self, session: &str, epoch: u64, id: &str, folder: &str) {
        let mut state = lock(&self.0);
        let Some(job) = state
            .job
            .as_mut()
            .filter(|job| job.session == session && job.epoch == epoch && job.id == id)
        else {
            return;
        };
        if let Some(row) = job.rows.get_mut(folder) {
            row.outcome = None;
            row.written = true;
        }
        if job.rows.values().all(|row| row.written) {
            state.job = None;
        }
    }

    pub(super) fn drop_job(&self, session: &str, id: &str) {
        let mut state = lock(&self.0);
        if state
            .job
            .as_ref()
            .is_some_and(|job| job.session == session && job.id == id)
        {
            state.job = None;
        }
    }

    pub(super) fn drop_session(&self, epoch: u64) {
        let mut state = lock(&self.0);
        if state.job.as_ref().is_some_and(|job| job.epoch == epoch) {
            state.job = None;
        }
        if state
            .memory
            .as_ref()
            .is_some_and(|memory| memory.epoch == epoch)
        {
            state.memory = None;
        }
    }
}

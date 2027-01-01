use super::events::*;
use crate::{
    library::{
        ports::{ScrapeSource, Site},
        scrape::{memory::AnswerMemory, queue::FolderLookup},
    },
    limits::{LIBRARY_SCRAPE_JOB_MAX_FOLDERS, LIBRARY_SCRAPE_MAX_FOLDERS},
    shared::sync::lock,
};
use mypikpak_domain::{error::DomainError, library::*};
use std::{
    collections::{HashMap, VecDeque},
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Attempt {
    pub(super) folder: String,
    pub(super) number: u32,
}

#[derive(Clone, Copy)]
pub(super) enum ReadKind {
    Front,
    Back,
}

// reuse-ignore: describes what the scrape queue asks the blocking pool to read; no transfer reuse.
pub(super) enum ReadBatch {
    Front(Attempt),
    Back(Vec<Attempt>),
}

pub(super) struct Admitted {
    pub(super) route: Option<Site>,
    pub(super) attempt: Attempt,
    pub(super) work: Result<FolderLookup, DomainError>,
}

pub(super) struct AttemptWork {
    pub(super) attempt: Attempt,
    pub(super) work: Result<FolderLookup, DomainError>,
}

enum Prepared {
    Reading,
    Ready {
        route: Option<Site>,
        work: Result<FolderLookup, DomainError>,
    },
}

struct Row {
    attempt: u32,
    stage: Option<ScrapeStage>,
    outcome: Option<ScrapeProgressEvent>,
    written: bool,
    open: bool,
    prepared: Option<Prepared>,
}

impl Default for Row {
    fn default() -> Self {
        Self {
            attempt: crate::limits::SCRAPE_FIRST_ATTEMPT,
            stage: None,
            outcome: None,
            written: false,
            open: false,
            prepared: None,
        }
    }
}

impl Row {
    fn pending(&self) -> bool {
        !self.written && self.outcome.is_none()
    }
}

enum AdmitStep {
    Admitted(Admitted),
    Blocked,
    Done,
}

pub(super) struct Job {
    source: Option<Arc<dyn ScrapeSource>>,
    lookup_guard: Option<Box<dyn Send>>,
    session: String,
    pub(super) epoch: u64,
    id: String,
    owner: ScrapeOwner,
    last_used_ms: i64,
    _cancel: watch::Sender<()>,
    wake: UnboundedSender<()>,
    sink: Sink,
    rows: HashMap<String, Row>,
    order: Vec<String>,
    front: VecDeque<Attempt>,
    back: VecDeque<Attempt>,
    front_reading: bool,
    back_reading: bool,
}

impl Job {
    #[cfg(test)]
    pub(super) fn new(
        session: &str,
        epoch: u64,
        id: &str,
        folders: &[String],
        sink: Sink,
    ) -> (Self, watch::Receiver<()>, UnboundedReceiver<()>) {
        Self::new_placed(
            session,
            epoch,
            id,
            folders,
            ScrapePlacement::Back,
            ScrapeOwner::Page,
            0,
            sink,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn new_placed(
        session: &str,
        epoch: u64,
        id: &str,
        folders: &[String],
        placement: ScrapePlacement,
        owner: ScrapeOwner,
        now_ms: i64,
        sink: Sink,
    ) -> (Self, watch::Receiver<()>, UnboundedReceiver<()>) {
        let (cancel, stop) = watch::channel(());
        let (wake, waking) = unbounded_channel::<()>();
        let mut front: VecDeque<Attempt> = VecDeque::new();
        let mut back: VecDeque<Attempt> = VecDeque::new();
        let queue = match placement {
            ScrapePlacement::Front => &mut front,
            ScrapePlacement::Back => &mut back,
        };
        for folder in folders {
            queue.push_back(Attempt {
                folder: folder.clone(),
                number: crate::limits::SCRAPE_FIRST_ATTEMPT,
            });
        }
        (
            Self {
                source: None,
                lookup_guard: None,
                session: session.into(),
                epoch,
                id: id.into(),
                owner,
                last_used_ms: now_ms,
                _cancel: cancel,
                wake,
                sink,
                rows: folders
                    .iter()
                    .map(|folder| (folder.clone(), Row::default()))
                    .collect(),
                order: Vec::with_capacity(folders.len()),
                front,
                back,
                front_reading: false,
                back_reading: false,
            },
            stop,
            waking,
        )
    }

    pub(super) fn touch(&mut self, now_ms: i64) {
        self.last_used_ms = now_ms;
    }

    pub(super) fn is_idle_expired(&self, now_ms: i64, idle_ms: i64) -> bool {
        now_ms.saturating_sub(self.last_used_ms) >= idle_ms
    }

    pub(super) fn set_source(&mut self, source: Arc<dyn ScrapeSource>) {
        self.source = Some(source);
        self.refresh_lookup_guard();
    }

    fn refresh_lookup_guard(&mut self) {
        if self.rows.values().any(Row::pending) {
            if self.lookup_guard.is_none() {
                self.lookup_guard = self
                    .source
                    .as_ref()
                    .and_then(|source| source.begin_lookup());
            }
        } else {
            self.lookup_guard = None;
        }
    }

    // reuse-ignore: the scrape job owns its two-ended queue; the transfer scheduler has a different one.
    fn remove_queued(&mut self, folder: &str) {
        self.front.retain(|entry| entry.folder != folder);
        self.back.retain(|entry| entry.folder != folder);
    }

    pub(super) fn join(
        &mut self,
        folders: &[String],
        placement: ScrapePlacement,
    ) -> Result<(), DomainError> {
        let added = folders
            .iter()
            .filter(|folder| !self.rows.contains_key(*folder))
            .count();
        if self.rows.len() + added > LIBRARY_SCRAPE_JOB_MAX_FOLDERS {
            return Err(DomainError::InvalidInput);
        }
        let mut changed = false;
        match placement {
            ScrapePlacement::Back => {
                for folder in folders {
                    if self.rows.contains_key(folder) {
                        continue;
                    }
                    self.rows.insert(folder.clone(), Row::default());
                    self.back.push_back(Attempt {
                        folder: folder.clone(),
                        number: crate::limits::SCRAPE_FIRST_ATTEMPT,
                    });
                    changed = true;
                }
            }
            ScrapePlacement::Front => {
                enum FrontAction {
                    Add(String),
                    Restart(String, u32),
                    Move(String, u32),
                    Skip,
                }
                let mut actions = Vec::with_capacity(folders.len());
                for folder in folders {
                    let action = match self.rows.get(folder) {
                        None => FrontAction::Add(folder.clone()),
                        Some(row) if row.open => FrontAction::Skip,
                        Some(row) if row.pending() => {
                            FrontAction::Move(folder.clone(), row.attempt)
                        }
                        Some(row) => {
                            let number = row
                                .attempt
                                .checked_add(1)
                                .ok_or(DomainError::InvalidInput)?;
                            FrontAction::Restart(folder.clone(), number)
                        }
                    };
                    actions.push(action);
                }
                for action in actions.into_iter().rev() {
                    match action {
                        FrontAction::Skip => {}
                        FrontAction::Add(folder) => {
                            self.rows.insert(folder.clone(), Row::default());
                            self.front.push_front(Attempt {
                                folder,
                                number: crate::limits::SCRAPE_FIRST_ATTEMPT,
                            });
                            changed = true;
                        }
                        FrontAction::Move(folder, number) => {
                            self.remove_queued(&folder);
                            self.front.push_front(Attempt { folder, number });
                            changed = true;
                        }
                        FrontAction::Restart(folder, number) => {
                            self.remove_queued(&folder);
                            if let Some(row) = self.rows.get_mut(&folder) {
                                row.attempt = number;
                                row.stage = None;
                                row.outcome = None;
                                row.written = false;
                                row.open = false;
                                row.prepared = None;
                            }
                            self.front.push_front(Attempt { folder, number });
                            changed = true;
                        }
                    }
                }
            }
        }
        if changed {
            self.refresh_lookup_guard();
            let _ = self.wake.send(());
        }
        Ok(())
    }

    pub(super) fn take_read_batch(&mut self) -> Option<ReadBatch> {
        if !self.front_reading {
            let found = self.front.iter().find_map(|attempt| {
                let row = self.rows.get(&attempt.folder)?;
                (row.attempt == attempt.number
                    && row.pending()
                    && !row.open
                    && row.prepared.is_none())
                .then(|| attempt.clone())
            });
            if let Some(attempt) = found {
                if let Some(row) = self.rows.get_mut(&attempt.folder) {
                    row.prepared = Some(Prepared::Reading);
                }
                self.front_reading = true;
                return Some(ReadBatch::Front(attempt));
            }
        }
        if !self.back_reading {
            let mut chosen = Vec::new();
            for attempt in self.back.iter() {
                if chosen.len() == LIBRARY_SCRAPE_MAX_FOLDERS {
                    break;
                }
                let valid = self.rows.get(&attempt.folder).is_some_and(|row| {
                    row.attempt == attempt.number
                        && row.pending()
                        && !row.open
                        && row.prepared.is_none()
                });
                if valid {
                    chosen.push(attempt.clone());
                }
            }
            if !chosen.is_empty() {
                for attempt in &chosen {
                    if let Some(row) = self.rows.get_mut(&attempt.folder) {
                        row.prepared = Some(Prepared::Reading);
                    }
                }
                self.back_reading = true;
                return Some(ReadBatch::Back(chosen));
            }
        }
        None
    }

    pub(super) fn complete_read(
        &mut self,
        folder: &str,
        attempt: u32,
        route: Option<Site>,
        work: Result<FolderLookup, DomainError>,
        kind: ReadKind,
    ) {
        match kind {
            ReadKind::Front => self.front_reading = false,
            ReadKind::Back => self.back_reading = false,
        }
        if let Some(row) = self.rows.get_mut(folder)
            && row.attempt == attempt
            && row.pending()
            && !row.open
            && matches!(row.prepared, Some(Prepared::Reading))
        {
            row.prepared = Some(Prepared::Ready { route, work });
        }
    }

    pub(super) fn admit_next(&mut self, busy: &[Option<Site>]) -> Option<Admitted> {
        match Self::admit_queue(&mut self.front, &mut self.rows, busy) {
            AdmitStep::Admitted(admitted) => Some(admitted),
            AdmitStep::Blocked => None,
            AdmitStep::Done => match Self::admit_queue(&mut self.back, &mut self.rows, busy) {
                AdmitStep::Admitted(admitted) => Some(admitted),
                _ => None,
            },
        }
    }

    // reuse-ignore: admits the next ready queue entry for its free site lane.
    fn admit_queue(
        queue: &mut VecDeque<Attempt>,
        rows: &mut HashMap<String, Row>,
        busy: &[Option<Site>],
    ) -> AdmitStep {
        let mut index = 0;
        while index < queue.len() {
            let attempt = queue[index].clone();
            let valid = match rows.get(&attempt.folder) {
                Some(row) => row.attempt == attempt.number && row.pending() && !row.open,
                None => false,
            };
            if !valid {
                queue.remove(index);
                continue;
            }
            let route = match rows
                .get(&attempt.folder)
                .and_then(|row| row.prepared.as_ref())
            {
                Some(Prepared::Ready { route, .. }) => *route,
                _ => return AdmitStep::Blocked,
            };
            if busy.contains(&route) {
                index += 1;
                continue;
            }
            let Some(row) = rows.get_mut(&attempt.folder) else {
                return AdmitStep::Blocked;
            };
            let Some(Prepared::Ready { route, work }) = row.prepared.take() else {
                return AdmitStep::Blocked;
            };
            row.open = true;
            queue.remove(index);
            return AdmitStep::Admitted(Admitted {
                route,
                attempt,
                work,
            });
        }
        AdmitStep::Done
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

    #[cfg(test)]
    pub(super) fn finish(
        &mut self,
        folder: &str,
        attempt: u32,
        outcome: ScrapeOutcome,
        refused_by: Option<ScrapeSourceKind>,
    ) {
        self.finish_with_retry(folder, attempt, outcome, refused_by, None);
    }

    pub(super) fn finish_with_retry(
        &mut self,
        folder: &str,
        attempt: u32,
        outcome: ScrapeOutcome,
        refused_by: Option<ScrapeSourceKind>,
        retry_after_ms: Option<u64>,
    ) {
        self.publish(folder, attempt, outcome, refused_by, retry_after_ms, false);
    }

    fn publish(
        &mut self,
        folder: &str,
        attempt: u32,
        outcome: ScrapeOutcome,
        refused_by: Option<ScrapeSourceKind>,
        retry_after_ms: Option<u64>,
        chosen: bool,
    ) {
        let event = ScrapeProgressEvent {
            session_id: self.session.clone(),
            job_id: self.id.clone(),
            folder_id: folder.into(),
            attempt,
            outcome,
            refused_by,
            retry_after_ms,
        };
        let Some(row) = self.active_row(folder, attempt) else {
            return;
        };
        row.outcome = Some(event.clone());
        row.open = false;
        row.prepared = None;
        row.stage = None;
        if attempt == crate::limits::SCRAPE_FIRST_ATTEMPT {
            self.order.push(folder.into());
        }
        self.sink.send(ScrapeJobEvent::Outcome(event), chosen);
        self.refresh_lookup_guard();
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
        for attempt in &attempts {
            self.remove_queued(&attempt.folder);
        }
        for attempt in &attempts {
            if let Some(row) = self.rows.get_mut(&attempt.folder) {
                row.attempt = attempt.number;
                row.stage = None;
                row.outcome = None;
                row.written = false;
                row.open = false;
                row.prepared = None;
            }
        }
        for attempt in attempts.iter().rev() {
            self.front.push_front(attempt.clone());
        }
        self.refresh_lookup_guard();
        if self.wake.send(()).is_err() {
            self.lookup_guard = None;
            return Err(DomainError::OperationNotFound);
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
        row.open = false;
        row.prepared = None;
        self.publish(
            folder,
            attempt,
            ScrapeOutcome::Matched(Box::new(picked)),
            None,
            None,
            true,
        );
        Ok(())
    }

    pub(super) fn candidate_cover(
        &self,
        folder: &str,
        candidate: &str,
    ) -> Result<Option<String>, DomainError> {
        let row = self.rows.get(folder).ok_or(DomainError::InvalidInput)?;
        let Some(ScrapeOutcome::Ambiguous(options)) =
            row.outcome.as_ref().map(|event| &event.outcome)
        else {
            return Err(DomainError::InvalidInput);
        };
        let hit = options
            .iter()
            .find(|hit| hit.candidate_id == candidate)
            .ok_or(DomainError::InvalidInput)?;
        Ok((!hit.metadata.fanart.is_empty()).then(|| hit.metadata.fanart.clone()))
    }

    pub(super) fn candidate_cover_presence(
        &self,
        folder: &str,
    ) -> Result<Vec<(String, bool)>, DomainError> {
        let row = self.rows.get(folder).ok_or(DomainError::InvalidInput)?;
        let Some(ScrapeOutcome::Ambiguous(options)) =
            row.outcome.as_ref().map(|event| &event.outcome)
        else {
            return Err(DomainError::InvalidInput);
        };
        Ok(options
            .iter()
            .map(|hit| (hit.candidate_id.clone(), !hit.metadata.fanart.is_empty()))
            .collect())
    }

    pub(super) fn matched_ids(&self) -> Vec<String> {
        self.order
            .iter()
            .filter(|folder| {
                self.rows.get(*folder).is_some_and(|row| {
                    !row.written
                        && matches!(
                            row.outcome.as_ref().map(|event| &event.outcome),
                            Some(ScrapeOutcome::Matched(_))
                        )
                })
            })
            .cloned()
            .collect()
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
            let mut event = event.clone();
            event.retry_after_ms = if matches!(event.refused_by, Some(ScrapeSourceKind::JavDb)) {
                self.source
                    .as_ref()
                    .and_then(|source| source.retry_after_ms())
            } else {
                None
            };
            rows.push(event);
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
    requests: HashMap<(u64, String), String>,
}

pub(in crate::library) struct Started {
    pub(super) stop: watch::Receiver<()>,
    pub(super) wake: UnboundedReceiver<()>,
    pub(super) memory: Arc<AnswerMemory>,
    pub(super) watch_session: Option<watch::Receiver<()>>,
}

#[derive(Default)]
pub(in crate::library) struct Jobs(Mutex<State>);

impl Jobs {
    #[cfg(test)]
    pub(super) fn start(
        &self,
        session: &str,
        epoch: u64,
        id: &str,
        folders: &[String],
        sink: Sink,
    ) -> Result<Started, DomainError> {
        let (_, started) = self.join(
            session,
            epoch,
            id,
            None,
            folders,
            ScrapePlacement::Back,
            ScrapeOwner::Page,
            0,
            sink,
        )?;
        started.ok_or(DomainError::RequestConflict)
    }

    // reuse-ignore: joins the session-bound scrape job queue; start_preview owns the worker lifecycle.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn join(
        &self,
        session: &str,
        epoch: u64,
        new_id: &str,
        request_id: Option<&str>,
        folders: &[String],
        placement: ScrapePlacement,
        owner: ScrapeOwner,
        now_ms: i64,
        sink: Sink,
    ) -> Result<(String, Option<Started>), DomainError> {
        let mut state = lock(&self.0);
        if let Some(id) = request_id
            && let Some(job_id) = state.requests.get(&(epoch, id.to_owned())).cloned()
        {
            return Ok((job_id, None));
        }
        // B8: a CLI preview never joins an open job (page or CLI); it answers busy.
        let existing = if let Some(job) = state
            .job
            .as_mut()
            .filter(|job| job.session == session && job.epoch == epoch)
        {
            if owner == ScrapeOwner::Cli {
                return Err(DomainError::RequestConflict);
            }
            job.join(folders, placement)?;
            job.touch(now_ms);
            Some(job.id.clone())
        } else {
            None
        };
        if let Some(id) = existing {
            if let Some(request) = request_id {
                state
                    .requests
                    .insert((epoch, request.to_owned()), id.clone());
            }
            return Ok((id, None));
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
        let (job, stop, wake) = Job::new_placed(
            session, epoch, new_id, folders, placement, owner, now_ms, sink,
        );
        state.job = Some(job);
        if let Some(request) = request_id {
            state
                .requests
                .insert((epoch, request.to_owned()), new_id.to_owned());
        }
        Ok((
            new_id.to_owned(),
            Some(Started {
                stop,
                wake,
                memory,
                watch_session,
            }),
        ))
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
        job.remove_queued(folder);
        if let Some(row) = job.rows.get_mut(folder) {
            row.outcome = None;
            row.written = true;
            row.open = false;
            row.prepared = None;
            row.stage = None;
        }
        if job.rows.values().all(|row| row.written) {
            state.job = None;
            state.requests.retain(|_, job_id| job_id.as_str() != id);
        }
    }

    /// B14: closing the scrape panel ends only a job of the page.
    pub(super) fn drop_job(&self, session: &str, id: &str) {
        self.drop_job_by(session, id, ScrapeOwner::Page);
    }

    /// Drops the job only when it belongs to `owner`.
    pub(super) fn drop_job_by(&self, session: &str, id: &str, owner: ScrapeOwner) {
        let mut state = lock(&self.0);
        if state
            .job
            .as_ref()
            .is_some_and(|job| job.session == session && job.id == id && job.owner == owner)
        {
            state.job = None;
            state.requests.retain(|_, job_id| job_id.as_str() != id);
        }
    }

    /// Ruling 1: counts an open scrape job while it has been used within `idle_ms`.
    // reuse-ignore: scrape job idle counter; organize/mod.rs counts organize runs and plans
    pub(super) fn active_work_count(&self, now_ms: i64, idle_ms: i64) -> usize {
        let mut state = lock(&self.0);
        let expired_id = state
            .job
            .as_ref()
            .filter(|job| job.is_idle_expired(now_ms, idle_ms))
            .map(|job| job.id.clone());
        if let Some(id) = expired_id {
            state.job = None;
            state.requests.retain(|_, job_id| job_id != &id);
            return 0;
        }
        usize::from(state.job.is_some())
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
        state
            .requests
            .retain(|(request_epoch, _), _| *request_epoch != epoch);
    }
}

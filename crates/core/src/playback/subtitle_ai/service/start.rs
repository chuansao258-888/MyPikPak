//! Start and stop. SAI-R6: a run goes on from its stored lines; SAI-R5: another
//! source language or sound track starts it anew.

use super::super::{
    LanguageCode, RunKey, RunSnapshot, RunState, StoredRun, can_listen_to, parts_are_ready,
    translate,
};
use super::{
    SubtitleAiService,
    active::ActiveRun,
    queue::{State, Worker},
};
use crate::{
    limits::SAI_MIN_BATTERY_PERCENT,
    shared::{ids, store_call::store_call, sync::lock},
};
use mypikpak_domain::{drive::EntryId, error::DomainError};
use std::{fmt, sync::Arc};

#[derive(Clone, PartialEq, Eq)]
pub struct StartRequest {
    pub entry: EntryId,
    pub target: LanguageCode,
    /// `None`: the engine finds the language.
    pub source: Option<LanguageCode>,
    /// The track that the player uses, `None` for the first one.
    pub audio_track: Option<String>,
    pub position_ms: u64,
    /// Length of the film.
    pub duration_ms: u64,
    pub video_name: String,
    /// `None`: the video lies in the root folder.
    pub parent: Option<EntryId>,
    /// A video of somebody's share.
    pub shared: bool,
    /// The user started it in a player, so it goes before the waiting runs.
    pub from_player: bool,
    pub ignore_battery: bool,
}

impl fmt::Debug for StartRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartRequest")
            .field("entry", &self.entry)
            .field("target", &self.target)
            .field("source", &self.source)
            .field("position_ms", &self.position_ms)
            .field("duration_ms", &self.duration_ms)
            .field("shared", &self.shared)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartOutcome {
    Started(RunSnapshot),
    /// SAI-R9: 「仍然开始」 sends the request again with `ignore_battery`.
    LowBattery,
    /// SAI-R2: the page asks before anything is loaded.
    PartsMissing,
}

impl SubtitleAiService {
    // reuse-ignore: begins or joins a run; stored_of_entry only reads the newest stored one
    pub async fn start(
        self: &Arc<Self>,
        expected_session_id: &str,
        request: StartRequest,
    ) -> Result<StartOutcome, DomainError> {
        let account = self.deps.session.committed_account(expected_session_id)?;
        let can_listen = request
            .source
            .as_ref()
            .is_none_or(|source| can_listen_to(source.as_str()));
        if !can_listen || !translate::can_translate_into(request.target.as_str()) {
            return Err(DomainError::InvalidInput);
        }
        let key = RunKey {
            account,
            entry: request.entry.clone(),
            target: request.target.clone(),
        };
        if let Some(snapshot) = self.join_active(&key, &request) {
            return Ok(StartOutcome::Started(snapshot));
        }
        if let Some(refusal) = self.refusal(&request) {
            return Ok(refusal);
        }
        let (runs, wanted) = (Arc::clone(&self.deps.runs), key.clone());
        let kept = store_call(move || runs.load_run(&wanted)).await?;
        let stored = match kept {
            Some(run) if is_the_same(&run, &request) && !is_empty_done(&run) => StoredRun {
                state: RunState::Waiting,
                video_name: request.video_name.clone(),
                parent: request.parent.clone(),
                duration_ms: if request.duration_ms == 0 {
                    run.duration_ms
                } else {
                    request.duration_ms
                },
                ..run
            },
            _ => new_run(key, &request, self.deps.clock.now_ms()),
        };
        let run = ActiveRun::new(
            expected_session_id,
            stored,
            request.position_ms,
            request.shared,
        );
        self.admit(Arc::new(run), request.from_player)
            .await
            .map(StartOutcome::Started)
    }

    /// 「停止」. The lines stay, a later start goes on from them. A finished film
    /// has nothing left to stop: its small file goes on.
    pub fn stop(&self, run_id: &str) {
        let mut state = lock(&self.state);
        if let Some(run) = state.by_id(run_id)
            && run.state() != RunState::Uploading
        {
            run.set_state(RunState::Stopped);
            run.stop();
            state.end(&run);
            self.publish(&state);
        }
    }

    fn refusal(&self, request: &StartRequest) -> Option<StartOutcome> {
        if !parts_are_ready(&self.deps.parts.watch().borrow()) {
            return Some(StartOutcome::PartsMissing);
        }
        let is_low = self
            .deps
            .computer
            .battery_percent()
            .is_some_and(|percent| percent < SAI_MIN_BATTERY_PERCENT);
        (is_low && !request.ignore_battery).then_some(StartOutcome::LowBattery)
    }

    /// A second start of a run that is there already only changes its place.
    fn join_active(&self, key: &RunKey, request: &StartRequest) -> Option<RunSnapshot> {
        let mut state = lock(&self.state);
        let run = state.by_key(key)?;
        if !run.stored_is(|stored| is_the_same(stored, request)) {
            return None;
        }
        if request.from_player {
            state.bring_to_front(&key.entry);
            self.publish(&state);
        }
        Some(run.snapshot())
    }

    async fn admit(
        self: &Arc<Self>,
        run: Arc<ActiveRun>,
        first: bool,
    ) -> Result<RunSnapshot, DomainError> {
        if lock(&self.state).is_full() {
            return Err(DomainError::RequestConflict);
        }
        self.save(&run).await?;
        let mut state = lock(&self.state);
        if let Some(active) = state.by_key(run.key()) {
            if active.run_id() == run.run_id() {
                return Ok(active.snapshot());
            }
            active.stop();
            state.remove(&active);
            self.unseen.forget(&active);
        }
        self.ensure_worker(&mut state, &run.key().account)?;
        state.enqueue(Arc::clone(&run), first);
        self.publish(&state);
        self.wake.notify_one();
        if run.srt_text().is_some() {
            self.unseen.add(&run);
        }
        Ok(run.snapshot())
    }

    fn ensure_worker(
        self: &Arc<Self>,
        state: &mut State,
        account: &str,
    ) -> Result<(), DomainError> {
        if state
            .worker
            .as_ref()
            .is_some_and(|worker| worker.account == account && !worker.handle.is_finished())
        {
            return Ok(());
        }
        let tasks = &self.deps.tasks;
        let service = Arc::clone(self);
        let handle = tasks
            .try_spawn(
                "playback.subtitle-ai",
                tasks.account_scope(account),
                async move { service.work().await },
            )
            .ok_or(DomainError::SessionChanged)?;
        state.worker = Some(Worker {
            account: account.to_owned(),
            handle,
        });
        Ok(())
    }
}

fn is_empty_done(run: &StoredRun) -> bool {
    run.state == RunState::Done && run.duration_ms == 0 && run.lines.is_empty()
}

fn is_the_same(run: &StoredRun, request: &StartRequest) -> bool {
    let same_source = run.asked_source == request.source
        || (request.source.is_some() && run.source == request.source);
    same_source && run.audio_track == request.audio_track
}

// reuse-ignore: the only constructor of a fresh `StoredRun`
fn new_run(key: RunKey, request: &StartRequest, now_ms: i64) -> StoredRun {
    StoredRun {
        request_id: ids::new_operation_id(&now_ms.to_le_bytes(), "sai", &[&key.entry.0]).0,
        key,
        asked_source: request.source.clone(),
        source: request.source.clone(),
        audio_track: request.audio_track.clone(),
        video_name: request.video_name.clone(),
        parent: request.parent.clone(),
        duration_ms: request.duration_ms,
        done_pieces: Vec::new(),
        lines: Vec::new(),
        state: RunState::Waiting,
        uploaded: None,
        uploaded_name: None,
        updated_at_ms: now_ms,
    }
}

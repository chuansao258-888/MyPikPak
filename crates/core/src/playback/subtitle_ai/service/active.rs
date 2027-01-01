//! One run in memory: what is stored of it, and where it works.

use super::super::{
    LanguageCode, Piece, RunKey, RunSnapshot, RunState, StoredRun, TranslatedLine, language, merge,
    rounds::{Cursor, add_done, goes_on_after},
    srt,
};
use crate::{limits::SAI_BACKGROUND_LINES, shared::sync::lock};
use mypikpak_domain::drive::EntryId;
use std::{
    future::pending,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::watch;

pub(super) struct ActiveRun {
    run_id: String,
    key: RunKey,
    login_session: String,
    /// A video of somebody's share has no place for a file.
    shared: bool,
    stop: watch::Sender<bool>,
    /// SAI-R12: the notice that it goes on without the player was given.
    told: AtomicBool,
    work: Mutex<Work>,
}

struct Work {
    stored: StoredRun,
    cursor: Cursor,
    /// Sum of language votes across rounds, in memory only.
    votes: Vec<(LanguageCode, f32)>,
    /// Earlier rounds are forgotten at most once when the leader changes.
    restarted_for_language: bool,
}

impl ActiveRun {
    pub(super) fn new(
        login_session: &str,
        stored: StoredRun,
        position_ms: u64,
        shared: bool,
    ) -> Self {
        Self {
            run_id: stored.request_id.clone(),
            key: stored.key.clone(),
            login_session: login_session.to_owned(),
            shared,
            stop: watch::Sender::new(false),
            told: AtomicBool::new(false),
            work: Mutex::new(Work {
                votes: language::first_votes(&stored),
                stored,
                cursor: Cursor::at(position_ms),
                restarted_for_language: false,
            }),
        }
    }

    pub(super) fn run_id(&self) -> &str {
        &self.run_id
    }

    pub(super) fn key(&self) -> &RunKey {
        &self.key
    }

    pub(super) fn login_session(&self) -> &str {
        &self.login_session
    }

    pub(super) fn is_shared(&self) -> bool {
        self.shared
    }

    pub(super) fn stop(&self) {
        self.stop.send_replace(true);
    }

    pub(super) async fn stopped(&self) {
        let mut stop = self.stop.subscribe();
        if stop.wait_for(|stop| *stop).await.is_err() {
            pending::<()>().await;
        }
    }

    /// True for the first call only.
    pub(super) fn is_first_notice(&self) -> bool {
        !self.told.swap(true, Ordering::Relaxed)
    }

    pub(super) fn state(&self) -> RunState {
        lock(&self.work).stored.state
    }

    pub(super) fn set_state(&self, state: RunState) {
        lock(&self.work).stored.state = state;
    }

    pub(super) fn snapshot(&self) -> RunSnapshot {
        lock(&self.work).stored.snapshot()
    }

    pub(super) fn stored_is(&self, test: impl FnOnce(&StoredRun) -> bool) -> bool {
        test(&lock(&self.work).stored)
    }

    /// A run that works now is a stopped one for the next start of the app.
    pub(super) fn state_at_rest(&self) -> RunState {
        match self.state() {
            RunState::Waiting | RunState::Listening | RunState::Translating => RunState::Stopped,
            at_rest => at_rest,
        }
    }

    pub(super) fn to_store(&self, state: RunState, now_ms: i64) -> StoredRun {
        StoredRun {
            state,
            updated_at_ms: now_ms,
            ..lock(&self.work).stored.clone()
        }
    }

    /// The next piece, and whether the user waits for its first lines.
    pub(super) fn next_piece(&self, position_ms: Option<u64>) -> Option<(Piece, bool)> {
        let mut work = lock(&self.work);
        let Work { stored, cursor, .. } = &mut *work;
        let piece = cursor.next_piece(stored.duration_ms, &stored.done_pieces, position_ms)?;
        Some((piece, cursor.is_first_round()))
    }

    pub(super) fn goes_on_after(&self, piece: Piece) -> bool {
        let work = lock(&self.work);
        goes_on_after(piece, work.stored.duration_ms, &work.stored.done_pieces)
    }

    pub(super) fn video_name(&self) -> String {
        lock(&self.work).stored.video_name.clone()
    }

    pub(super) fn duration_ms(&self) -> u64 {
        lock(&self.work).stored.duration_ms
    }

    pub(super) fn set_duration_ms(&self, duration_ms: u64) {
        lock(&self.work).stored.duration_ms = duration_ms;
    }

    pub(super) fn audio_track(&self) -> Option<String> {
        lock(&self.work).stored.audio_track.clone()
    }

    /// The language to listen for; `None` while the engine has to find it.
    pub(super) fn sure_source(&self) -> Option<LanguageCode> {
        let work = lock(&self.work);
        if let Some(asked) = &work.stored.asked_source {
            return Some(asked.clone());
        }
        language::sure(&work.votes)
    }

    /// Adds a round's votes, updates `stored.source` to the leader, and forgets
    /// earlier rounds once if the leader differs from the previous source.
    // reuse-ignore: Locks run state, delegates vote summing to language::add_votes, and manages one-shot restart.
    pub(super) fn record_votes(&self, votes: &[(LanguageCode, f32)]) -> Option<LanguageCode> {
        let mut work = lock(&self.work);
        if work.stored.asked_source.is_some() {
            return None;
        }
        language::add_votes(&mut work.votes, votes);
        let leader = language::leader(&work.votes)?;
        let changed = work
            .stored
            .source
            .as_ref()
            .is_some_and(|prev| prev != &leader);
        if changed
            && !work.restarted_for_language
            && (!work.stored.lines.is_empty() || !work.stored.done_pieces.is_empty())
        {
            work.stored.lines.clear();
            work.stored.done_pieces.clear();
            work.restarted_for_language = true;
        }
        work.stored.source = Some(leader.clone());
        Some(leader)
    }

    pub(super) fn set_source(&self, language: LanguageCode) {
        let stored = &mut lock(&self.work).stored;
        if stored.asked_source.is_none() && stored.source.is_none() {
            stored.source = Some(language);
        }
    }

    /// A piece that is done again loses the lines of the try before.
    pub(super) fn begin_piece(&self, piece: Piece) {
        lock(&self.work)
            .stored
            .lines
            .retain(|line| line.start_ms < piece.start_ms || line.start_ms >= piece.end_ms());
    }

    pub(super) fn finish_piece(&self, piece: Piece) {
        add_done(&mut lock(&self.work).stored.done_pieces, piece);
    }

    pub(super) fn add_lines(&self, lines: Vec<TranslatedLine>) {
        merge::add_lines(&mut lock(&self.work).stored.lines, lines);
    }

    pub(super) fn lines(&self) -> Vec<TranslatedLine> {
        lock(&self.work).stored.lines.clone()
    }

    /// The background of a block that starts here.
    pub(super) fn lines_before(&self, start_ms: u64) -> Vec<TranslatedLine> {
        let work = lock(&self.work);
        let lines = &work.stored.lines;
        let end = lines.partition_point(|line| line.start_ms < start_ms);
        lines[end.saturating_sub(SAI_BACKGROUND_LINES)..end].to_vec()
    }

    pub(super) fn parent(&self) -> Option<EntryId> {
        lock(&self.work).stored.parent.clone()
    }

    /// The file of this run on the drive.
    pub(super) fn uploaded(&self) -> Option<EntryId> {
        lock(&self.work).stored.uploaded.clone()
    }

    pub(super) fn set_uploaded(&self, file: EntryId) {
        lock(&self.work).stored.uploaded = Some(file);
    }

    pub(super) fn set_uploaded_name(&self, name: String) {
        lock(&self.work).stored.uploaded_name = Some(name);
    }

    pub(super) fn srt_text(&self) -> Option<String> {
        srt::write(&lock(&self.work).stored.lines)
    }
}

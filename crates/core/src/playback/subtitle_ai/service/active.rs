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
    /// Languages in which kept rounds of this run were heard before becoming sure.
    heard_languages: Vec<LanguageCode>,
}

impl ActiveRun {
    pub(super) fn new(
        login_session: &str,
        stored: StoredRun,
        position_ms: u64,
        shared: bool,
    ) -> Self {
        let mut heard_languages = Vec::new();
        if (!stored.lines.is_empty() || !stored.done_pieces.is_empty())
            && let Some(source) = &stored.source
        {
            heard_languages.push(source.clone());
        }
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
                heard_languages,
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

    /// Picks the language to listen in for this round from votes so far plus
    /// squared votes of `found` (without the line-rate factor).
    pub(super) fn pick_language(&self, found: &[(LanguageCode, f32)]) -> Option<LanguageCode> {
        let work = lock(&self.work);
        let mut candidate = work.votes.clone();
        language::add_votes(&mut candidate, &language::squared_votes(found));
        language::leader(&candidate)
    }

    /// Adds a looked-for round's weighted votes. Once the language becomes sure,
    /// forgets earlier rounds if any kept round (or this one) used another
    /// language. Returns `false` when this round itself used another language
    /// and must be left out so the cursor hears it again.
    // reuse-ignore: Updates in-memory votes after a looked-for round and forgets wrong-language rounds once sure.
    pub(super) fn finish_language_round(
        &self,
        found: &[(LanguageCode, f32)],
        round_language: &LanguageCode,
        kept_lines: usize,
        piece_ms: u64,
    ) -> bool {
        let mut work = lock(&self.work);
        if work.stored.asked_source.is_some() {
            return true;
        }
        let round_votes = language::votes_of(found, kept_lines, piece_ms);
        language::add_votes(&mut work.votes, &round_votes);
        if let Some(sure_lang) = language::sure(&work.votes) {
            let any_other = work.heard_languages.iter().any(|lang| lang != &sure_lang)
                || round_language != &sure_lang;
            if any_other {
                work.stored.lines.clear();
                work.stored.done_pieces.clear();
                work.heard_languages.clear();
            }
            work.stored.source = Some(sure_lang.clone());
            if round_language != &sure_lang {
                return false;
            }
            if !work.heard_languages.contains(round_language) {
                work.heard_languages.push(round_language.clone());
            }
            return true;
        }
        if kept_lines > 0 {
            work.stored.source = Some(round_language.clone());
            if !work.heard_languages.contains(round_language) {
                work.heard_languages.push(round_language.clone());
            }
        }
        true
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

//! One round: the sound of a piece, both passes of listening, translating block
//! by block. Every step begins at `checkpoint`.

use super::super::{
    Heard, HeardLine, LanguageCode, Piece, RunState, TranslatedLine, lines, merge,
    ports::SoundFile, rounds::end_in_a_silence, second_pass, translate,
};
use super::{SubtitleAiService, active::ActiveRun};
use mypikpak_domain::error::DomainError;
use std::{future::pending, sync::Arc};
use tokio::sync::watch;

impl SubtitleAiService {
    // reuse-ignore: the one sequence of the steps of a round
    pub(super) async fn round(
        &self,
        run: &Arc<ActiveRun>,
        piece: Piece,
        is_first_round: bool,
    ) -> Result<(), DomainError> {
        let sound = self.read_sound(run, piece).await?;
        let outcome = self.listen_round(run, &sound).await;
        self.deps.sound.clear().await;
        let (heard, found) = outcome?;
        let Heard {
            language,
            lines,
            voices,
        } = heard;
        if let Some(found) = found
            && !run.finish_language_round(&found, &language, lines.len(), piece.length_ms)
        {
            return self.save(run).await;
        }
        let piece = if run.goes_on_after(piece) {
            end_in_a_silence(piece, &voices, &lines)
        } else {
            piece
        };
        run.begin_piece(piece);
        let heard = merge::inside_piece(lines, piece, &run.lines());
        for block in translate::blocks(&heard, is_first_round) {
            self.checkpoint(run, RunState::Translating).await?;
            let lines = self.translate_block(run, block, &language).await?;
            run.add_lines(lines);
            self.save(run).await?;
            self.unseen.add(run);
        }
        run.finish_piece(piece);
        self.unseen.add(run);
        self.save(run).await
    }

    async fn listen_round(
        &self,
        run: &ActiveRun,
        sound: &SoundFile,
    ) -> Result<(Heard, Option<Vec<(LanguageCode, f32)>>), DomainError> {
        self.checkpoint(run, RunState::Listening).await?;
        if !self.deps.computer.engines_fit_together() {
            self.deps.translator.release().await;
        }
        let (asked_language, found) = match run.sure_source() {
            Some(sure) => (Some(sure), None),
            None => {
                let found = self.deps.speech.find_language(sound).await?;
                let picked = run.pick_language(&found);
                (picked, Some(found))
            }
        };
        let heard = self.hear(run, sound, asked_language).await?;
        Ok((heard, found))
    }

    /// Waits while a player buffers (SAI-R9) and compares the account; after it
    /// the run is in `next`. A stop takes effect at every await of a round.
    async fn checkpoint(&self, run: &ActiveRun, next: RunState) -> Result<(), DomainError> {
        let mut buffering = self.buffering.subscribe();
        if *buffering.borrow_and_update() {
            self.set_state(run, RunState::Waiting);
            becomes(&mut buffering, false).await;
        }
        self.check_account(run)?;
        self.set_state(run, next);
        Ok(())
    }

    /// Reading gives way at once when a player begins to buffer, and begins again
    /// afterwards.
    async fn read_sound(&self, run: &ActiveRun, piece: Piece) -> Result<SoundFile, DomainError> {
        let audio_track = run.audio_track();
        loop {
            self.checkpoint(run, RunState::Listening).await?;
            let mut buffering = self.buffering.subscribe();
            tokio::select! {
                biased;
                sound = self.deps.sound.piece(
                    &run.key().account,
                    &run.key().entry,
                    audio_track.as_deref(),
                    piece,
                ) => return sound,
                () = becomes(&mut buffering, true) => {}
            }
            self.deps.sound.clear().await;
        }
    }

    // reuse-ignore: runs both passes through the port `listen` and the pure rules
    async fn hear(
        &self,
        run: &ActiveRun,
        sound: &SoundFile,
        asked_language: Option<LanguageCode>,
    ) -> Result<Heard, DomainError> {
        let speech = &self.deps.speech;
        let first = speech.listen(sound, asked_language.as_ref(), &[]).await?;
        let places = second_pass::places(&first.voices, &first.lines);
        let second = if places.is_empty() {
            Vec::new()
        } else {
            self.checkpoint(run, RunState::Listening).await?;
            speech
                .listen(sound, Some(&first.language), &places)
                .await?
                .lines
        };
        let lines = lines::prepare(
            merge::merge(first.lines.clone(), second, &first.language),
            &first.voices,
        );
        Ok(Heard { lines, ..first })
    }

    /// A film in the target language keeps its lines as they were heard.
    // reuse-ignore: skips `translate` when the film is in the target language already
    async fn translate_block(
        &self,
        run: &ActiveRun,
        block: &[HeardLine],
        language: &LanguageCode,
    ) -> Result<Vec<TranslatedLine>, DomainError> {
        let target = &run.key().target;
        if language == target {
            return Ok(block
                .iter()
                .map(|line| TranslatedLine {
                    start_ms: line.start_ms,
                    end_ms: line.end_ms,
                    source: line.text.clone(),
                    text: line.text.clone(),
                })
                .collect());
        }
        let before = run.lines_before(block.first().map_or(0, |line| line.start_ms));
        translate::translate(&*self.deps.translator, block, target, &before).await
    }
}

/// Never returns when the service is gone: its work is dropped with it.
async fn becomes(flag: &mut watch::Receiver<bool>, wanted: bool) {
    if flag.wait_for(|now| *now == wanted).await.is_err() {
        pending::<()>().await;
    }
}

//! What the run learns of the player: SAI-R5 (position), SAI-R9 (buffering) and
//! SAI-R12 (opened, closed).

use super::super::ports::RunNotice;
use super::{
    SubtitleAiService,
    queue::{Player, State},
};
use crate::{playback::PlaybackObserver, shared::sync::lock};
use mypikpak_domain::playback::{MediaEntryRef, SessionKey};

impl SubtitleAiService {
    fn change_player(
        &self,
        key: &SessionKey,
        entry: &MediaEntryRef,
        change: impl FnOnce(&mut Player),
    ) {
        let mut state = lock(&self.state);
        let player = state
            .players
            .entry(key.playback_id.clone())
            .or_insert_with(|| Player::showing(entry));
        if player.entry != entry.entry_id {
            *player = Player::showing(entry);
        }
        change(player);
        self.follow_buffering(&state);
    }

    fn follow_buffering(&self, state: &State) {
        let is_buffering = state.players.values().any(|player| player.buffering);
        self.buffering
            .send_if_modified(|known| std::mem::replace(known, is_buffering) != is_buffering);
    }
}

impl Player {
    fn showing(entry: &MediaEntryRef) -> Self {
        Self {
            entry: entry.entry_id.clone(),
            position_ms: None,
            buffering: false,
        }
    }
}

impl PlaybackObserver for SubtitleAiService {
    fn opened(&self, key: &SessionKey, entry: &MediaEntryRef) {
        self.change_player(key, entry, |player| *player = Player::showing(entry));
        let mut state = lock(&self.state);
        state.bring_to_front(&entry.entry_id);
        self.publish(&state);
    }

    /// The new player buffers anew and says so itself.
    fn generation_changed(&self, key: &SessionKey, entry: &MediaEntryRef) {
        self.change_player(key, entry, |player| player.buffering = false);
    }

    fn position(&self, key: &SessionKey, entry: &MediaEntryRef, position_ms: u64) {
        self.change_player(key, entry, |player| player.position_ms = Some(position_ms));
    }

    fn buffering(&self, key: &SessionKey, entry: &MediaEntryRef, active: bool) {
        self.change_player(key, entry, |player| player.buffering = active);
    }

    fn closed(&self, key: &SessionKey, entry: &MediaEntryRef) {
        let going_on = {
            let mut state = lock(&self.state);
            state.players.remove(&key.playback_id);
            self.follow_buffering(&state);
            state.queued_for(&entry.entry_id)
        };
        for run in going_on {
            if run.is_first_notice() {
                self.tell(&run, RunNotice::GoesOn);
            }
        }
    }
}

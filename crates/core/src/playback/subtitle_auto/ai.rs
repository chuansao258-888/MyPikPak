//! SAI-R6 and SAI-R7: the list entry 「AI 字幕」 and the remembered file after
//! the upload. The stored run is read in a background task.

use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, MediaEntryRef, SessionKey, SubtitleFormat},
};

use crate::playback::{
    PlaybackService,
    ports::{RememberedSubtitleChoice, SUBTITLE_MAX_BYTES, SubtitleSource},
    session::SessionRecord,
};

/// The label of the one list entry while a run of this video has lines.
pub const AI_SUBTITLE_LABEL: &str = "AI 字幕";

impl PlaybackService {
    /// Connects the run service once, as `with_observer` does for the player.
    pub fn set_ai_subtitles(&self, source: Arc<dyn crate::playback::AiSubtitleSource>) {
        *crate::shared::sync::lock(&self.ai_subtitles) = Some(source);
    }

    pub(in crate::playback) fn ai_source(
        &self,
    ) -> Option<Arc<dyn crate::playback::AiSubtitleSource>> {
        crate::shared::sync::lock(&self.ai_subtitles).clone()
    }

    // reuse-ignore: background store read of AI lines; the page hears through send_candidates_changed
    /// SAI-R7: starts the store read without waiting for it.
    pub(in crate::playback) fn prefetch_ai_lines(&self, key: &SessionKey, entry: &MediaEntryRef) {
        let Some(source) = self.ai_source() else {
            return;
        };
        let Some(record) = self.slot(&key.window_label.0) else {
            return;
        };
        let account = record.account.clone();
        let entry_id = entry.entry_id.clone();
        let playback_id = key.playback_id.clone();
        self.tasks.spawn(
            "playback.subtitle-ai-lines",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let Ok(lines) = source.newest_lines(&account, &entry_id).await else {
                    return;
                };
                if record.is_released()
                    || record.playback_id != playback_id
                    || record.current_entry().entry_id != entry_id
                {
                    return;
                }
                let appeared = {
                    let mut core = crate::shared::sync::lock(&record.core);
                    let had = core
                        .ai_subtitle_text
                        .as_ref()
                        .is_some_and(|text| !text.is_empty());
                    core.ai_subtitle_text = lines.clone().filter(|text| !text.is_empty());
                    core.ai_subtitle_text.is_some() && !had
                };
                if appeared {
                    let key = record.key();
                    record.send_event(mypikpak_domain::playback::PlaybackEvent {
                        session: key,
                        kind:
                            mypikpak_domain::playback::PlaybackEventKind::SubtitleCandidatesChanged,
                        state: None,
                        position_ms: None,
                        tracks: None,
                        film: None,
                    });
                }
            },
        );
    }

    /// The grant id of the one AI entry, when this video has lines.
    pub(super) async fn ai_menu_grant(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
    ) -> Option<String> {
        {
            let core = crate::shared::sync::lock(&record.core);
            if core
                .ai_subtitle_text
                .as_ref()
                .is_some_and(|text| !text.is_empty())
            {
                drop(core);
                return Some(self.ensure_ai_grant(record));
            }
        }
        let source = self.ai_source()?;
        let account = record.account.clone();
        let entry = record.current_entry().entry_id;
        let lines = source.newest_lines(&account, &entry).await.ok().flatten()?;
        if lines.is_empty() || record.is_released() || record.playback_id != key.playback_id {
            return None;
        }
        if record.current_entry().entry_id != entry {
            return None;
        }
        crate::shared::sync::lock(&record.core).ai_subtitle_text = Some(lines);
        Some(self.ensure_ai_grant(record))
    }

    fn ensure_ai_grant(&self, record: &SessionRecord) -> String {
        let mut core = crate::shared::sync::lock(&record.core);
        if let Some(grant) = core.ai_subtitle_grant.clone() {
            return grant;
        }
        let grant = self.new_ai_subtitle_grant_id();
        core.ai_subtitle_grant = Some(grant.clone());
        grant
    }

    // reuse-ignore: menu choice of 「AI 字幕」 claims once, then attach_ai_subtitle loads the newest lines
    /// Choosing 「AI 字幕」 attaches the newest lines.
    pub(super) async fn select_ai_subtitle(
        &self,
        record: &Arc<SessionRecord>,
        key: &SessionKey,
        expected_session_id: &str,
        account: &str,
        grant_id: &str,
    ) -> Result<(), DomainError> {
        let entry = record.current_entry().entry_id;
        let generation = self.claim_ai_subtitle(key, expected_session_id).await?;
        let text = match self.ai_source() {
            Some(source) => source.newest_lines(account, &entry).await?,
            None => crate::shared::sync::lock(&record.core)
                .ai_subtitle_text
                .clone(),
        }
        .filter(|text| !text.is_empty() && text.len() <= SUBTITLE_MAX_BYTES)
        .ok_or(DomainError::SubtitleUnavailable)?;
        crate::shared::sync::lock(&record.core).ai_subtitle_text = Some(text.clone());
        self.attach_ai_subtitle(
            key,
            expected_session_id,
            SubtitleSource {
                grant_id: grant_id.to_owned(),
                file_name: AI_SUBTITLE_LABEL.into(),
                format: SubtitleFormat::Srt,
                text,
            },
            generation,
        )
        .await
    }

    /// SAI-R6: remember whether the last user choice of this video was 「AI 字幕」.
    pub(in crate::playback) fn note_ai_last_choice(
        &self,
        account: &str,
        entry: &EntryId,
        chosen: bool,
    ) {
        let mut chosen_videos = crate::shared::sync::lock(&self.ai_last_choice);
        let key = (account.to_owned(), entry.0.clone());
        if chosen {
            chosen_videos.insert(key);
        } else {
            chosen_videos.remove(&key);
        }
    }

    fn ai_was_last_choice(&self, account: &str, entry: &EntryId) -> bool {
        crate::shared::sync::lock(&self.ai_last_choice)
            .contains(&(account.to_owned(), entry.0.clone()))
    }

    // reuse-ignore: SAI-R6 stores the uploaded file as this video's remembered choice
    /// SAI-R6: after the upload, the remembered choice becomes the new file
    /// while the AI subtitle is still the chosen one.
    pub async fn remember_ai_upload(&self, account: &str, entry: &EntryId, file: &EntryId) {
        if entry.is_shared() {
            return;
        }
        let ai_chosen = if let Some((key, _)) = self.open_session_for(account, entry)
            && let Some(record) = self.slot(&key.window_label.0)
        {
            let core = crate::shared::sync::lock(&record.core);
            core.ai_subtitle_grant.is_some()
                && core.ai_subtitle_grant.as_deref() == core.state.subtitle_track.as_deref()
        } else {
            self.ai_was_last_choice(account, entry)
        };
        if !ai_chosen {
            return;
        }
        self.remember_subtitle_choice(
            account,
            entry,
            RememberedSubtitleChoice {
                kind: "cloud".into(),
                key: file.0.clone(),
            },
        )
        .await;
    }
}

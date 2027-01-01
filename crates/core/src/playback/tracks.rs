use std::sync::atomic::Ordering;

use mypikpak_domain::{
    error::DomainError,
    playback::{PickedSubtitleInfo, SessionKey, SubtitleFormat, TrackKind},
};

use super::{
    OpenedPlayback, PlaybackService,
    ports::{PickedSubtitle, SUBTITLE_MAX_BYTES, SubtitleSource},
    session::{DomainErrorKind, SessionRecord},
};

struct PickerGuard<'a>(&'a SessionRecord);

impl Drop for PickerGuard<'_> {
    fn drop(&mut self) {
        self.0.picker_active.store(false, Ordering::Release);
    }
}

impl PlaybackService {
    /// Allocate a grant for an AI subtitle in this playback service.
    pub fn new_ai_subtitle_grant_id(&self) -> String {
        let sequence = self.next_subtitle_grant_id.fetch_add(1, Ordering::Relaxed);
        format!(
            "ai-sub-{}",
            crate::shared::ids::new_id(&sequence.to_le_bytes())
        )
    }

    /// SAI-R7: claim the user's subtitle choice at the press, returning the
    /// selection generation that must still hold when the first lines attach.
    pub async fn claim_ai_subtitle(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<u64, DomainError> {
        let (record, account, _) = self.command_target(key, expected_session_id)?;
        let _command = self.lock_owned_command(&record, key, &account).await?;
        let generation = record.claim_subtitle_user_choice();
        let entry = record.current_entry().entry_id;
        self.remember_subtitle_choice(
            &account,
            &entry,
            super::ports::RememberedSubtitleChoice {
                kind: "ai".into(),
                key: String::new(),
            },
        )
        .await;
        Ok(generation)
    }

    // reuse-ignore: AI attach checks a prior claim generation without claiming again.
    /// SAI-R7: attach the first AI subtitle lines only while `generation`
    /// still holds; claims nothing and returns `SubtitleUnavailable` otherwise.
    pub async fn attach_ai_subtitle(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        source: SubtitleSource,
        generation: u64,
    ) -> Result<(), DomainError> {
        if source.grant_id.trim().is_empty() || source.text.len() > SUBTITLE_MAX_BYTES {
            return Err(DomainError::InvalidInput);
        }
        let (record, account, _) = self.command_target(key, expected_session_id)?;
        let _command = self.lock_owned_command(&record, key, &account).await?;
        if record.subtitle_auto_fence().0 != generation {
            return Err(DomainError::SubtitleUnavailable);
        }
        self.controller.load_subtitle(key, source.clone()).await?;
        self.still_owned(&record)
            .map_err(DomainErrorKind::into_error)?;
        if record.subtitle_auto_fence().0 != generation {
            return Err(DomainError::SubtitleUnavailable);
        }
        record.register_subtitle_grant(source.clone());
        let mut core = crate::shared::sync::lock(&record.core);
        if core.subtitle_selection_gen != generation {
            return Err(DomainError::SubtitleUnavailable);
        }
        let grant_id = source.grant_id.clone();
        core.ai_subtitle_grant = Some(grant_id.clone());
        core.ai_subtitle_text = Some(source.text.clone());
        core.state.subtitle_track = Some(grant_id.clone());
        drop(core);
        record.set_subtitle_selected_candidate(Some(format!("local:{grant_id}")));
        self.send_candidates_changed(&record, key);
        Ok(())
    }

    // reuse-ignore: AI start owns a grant and claims the user choice.
    /// Attach an AI subtitle as one explicit user choice.
    pub async fn start_ai_subtitle(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        source: SubtitleSource,
    ) -> Result<(), DomainError> {
        if source.grant_id.trim().is_empty() || source.text.len() > SUBTITLE_MAX_BYTES {
            return Err(DomainError::InvalidInput);
        }
        let generation = self.claim_ai_subtitle(key, expected_session_id).await?;
        self.attach_ai_subtitle(key, expected_session_id, source, generation)
            .await
    }

    // reuse-ignore: AI updates keep text while fencing reload against user choices.
    /// Update the stored lines; only reload the player while the choice holds.
    pub async fn update_ai_subtitle(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        grant: &str,
        text: String,
    ) -> Result<(), DomainError> {
        if text.len() > SUBTITLE_MAX_BYTES {
            return Err(DomainError::InvalidInput);
        }
        let (record, account, _) = self.command_target(key, expected_session_id)?;
        let _command = self.lock_owned_command(&record, key, &account).await?;
        let selected = {
            let mut core = crate::shared::sync::lock(&record.core);
            if core.ai_subtitle_grant.as_deref() != Some(grant) {
                return Err(DomainError::SubtitleUnavailable);
            }
            let selected = core.state.subtitle_track.as_deref() == Some(grant);
            let source = core
                .subtitle_grants
                .iter_mut()
                .find(|source| source.grant_id == grant)
                .ok_or(DomainError::SubtitleUnavailable)?;
            source.text.clone_from(&text);
            core.ai_subtitle_text = Some(text.clone());
            selected
        };
        if selected {
            self.controller.update_subtitle(key, grant, &text).await?;
            self.still_owned(&record)
                .map_err(DomainErrorKind::into_error)?;
        }
        Ok(())
    }

    /// M8-R59: select an embedded audio/subtitle track, a session-bound local
    /// subtitle grant, or `None` to disable.
    pub async fn select_track(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        kind: TrackKind,
        track_id: Option<String>,
    ) -> Result<OpenedPlayback, DomainError> {
        let (record, account, _) = self.command_target(key, expected_session_id)?;
        let _command = self.lock_owned_command(&record, key, &account).await?;
        if let Some(ref id) = track_id {
            if id.trim().is_empty() {
                return Err(DomainError::InvalidInput);
            }
            let in_tracks = record
                .current_state()
                .tracks
                .iter()
                .any(|t| t.track_id == *id && t.kind == kind);
            let in_grants = kind == TrackKind::Subtitle && record.has_subtitle_grant(id);
            if !in_tracks && !in_grants {
                return Err(DomainError::InvalidInput);
            }
        }
        if kind == TrackKind::Subtitle {
            record.claim_subtitle_user_choice();
        }
        let ai_source = if kind == TrackKind::Subtitle {
            let core = crate::shared::sync::lock(&record.core);
            track_id.as_ref().and_then(|id| {
                (core.ai_subtitle_grant.as_ref() == Some(id))
                    .then(|| {
                        core.subtitle_grants
                            .iter()
                            .find(|source| &source.grant_id == id)
                            .cloned()
                    })
                    .flatten()
            })
        } else {
            None
        };
        if let Some(source) = ai_source {
            self.controller.load_subtitle(key, source).await?;
        } else {
            self.controller
                .select_track(key, kind, track_id.as_deref())
                .await?;
        }
        self.still_owned(&record)
            .map_err(DomainErrorKind::into_error)?;
        match kind {
            TrackKind::Audio => record.set_audio_track(track_id),
            TrackKind::Subtitle => {
                let ai_chosen = track_id.as_deref().is_some_and(|id| {
                    crate::shared::sync::lock(&record.core)
                        .ai_subtitle_grant
                        .as_deref()
                        == Some(id)
                });
                record.set_subtitle_track(track_id.clone());
                let current = record.current_state();
                let embedded_selected = track_id
                    .as_ref()
                    .filter(|id| {
                        !record.has_subtitle_grant(id)
                            && current.tracks.iter().any(|track| {
                                track.track_id == **id && track.kind == TrackKind::Subtitle
                            })
                    })
                    .cloned();
                record.set_subtitle_selected_candidate(
                    embedded_selected.map(|id| format!("embedded:{id}")),
                );
                let choice = match track_id {
                    None => Some(("off", String::new())),
                    Some(id) if !record.has_subtitle_grant(&id) => {
                        super::subtitle_auto::embedded_candidates(&record.current_state().tracks)
                            .into_iter()
                            .find(|track| track.key == id)
                            .and_then(|track| super::subtitle_auto::embedded_remember_key(&track))
                            .map(|key| ("embedded", key))
                    }
                    _ => None,
                };
                if ai_chosen {
                    self.remember_subtitle_choice(
                        &account,
                        &record.current_entry().entry_id,
                        super::ports::RememberedSubtitleChoice {
                            kind: "ai".into(),
                            key: String::new(),
                        },
                    )
                    .await;
                } else if let Some((kind, key)) = choice {
                    self.remember_subtitle_choice(
                        &account,
                        &record.current_entry().entry_id,
                        super::ports::RememberedSubtitleChoice {
                            kind: kind.into(),
                            key,
                        },
                    )
                    .await;
                }
            }
        }
        Ok(Self::snapshot(&record))
    }

    /// M8-R59/M8-R71: opens the native subtitle picker WITHOUT holding the
    /// session command lock so ticks, seek, pause, and close proceed normally.
    /// At most one picker may be open per session; cancel returns `Ok(None)`.
    pub async fn pick_subtitle(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<Option<PickedSubtitleInfo>, DomainError> {
        let (record, account, _) = self.command_target(key, expected_session_id)?;
        self.authorize_media_command(&record, key, &account)?;
        let picker = self
            .subtitle_picker
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        if record
            .picker_active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(DomainError::InvalidInput);
        }
        let _picker_guard = PickerGuard(&record);
        let generation = {
            let _command = self.lock_command(&record, key, &account).await?;
            record.claim_subtitle_user_choice()
        };
        let Some(picked) = picker.pick(&key.window_label.0).await? else {
            return Ok(None);
        };
        self.still_owned(&record)
            .map_err(DomainErrorKind::into_error)?;
        if !record.holds(key) {
            return Err(DomainError::StaleSession);
        }
        let (format, text) = validate_and_decode_subtitle(&picked)?;
        self.attach_subtitle(
            &record,
            key,
            picked.file_name,
            (format, text),
            generation,
            None,
        )
        .await
        .map(Some)
    }

    /// Shared tail of every external subtitle source: hands decoded text to
    /// the controller and registers the session grant under the command lock.
    pub(super) async fn attach_subtitle(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        file_name: String,
        (format, text): (SubtitleFormat, String),
        generation: u64,
        remembered: Option<super::ports::RememberedSubtitleChoice>,
    ) -> Result<PickedSubtitleInfo, DomainError> {
        let _command = record.command_lock.lock().await;
        self.still_owned(record)
            .map_err(DomainErrorKind::into_error)?;
        if !record.holds(key) || record.subtitle_auto_fence().0 != generation {
            return Err(DomainError::StaleSession);
        }
        let grant_id = format!(
            "{}sub-{}",
            if remembered.is_none() { "local-" } else { "" },
            self.next_subtitle_grant_id.fetch_add(1, Ordering::Relaxed)
        );
        let source = SubtitleSource {
            grant_id: grant_id.clone(),
            file_name: file_name.clone(),
            format,
            text,
        };
        self.controller
            .load_subtitle(key, source.clone())
            .await
            .map_err(|err| match err {
                DomainError::StaleSession | DomainError::SessionChanged => err,
                _ => DomainError::SubtitleUnavailable,
            })?;
        self.still_owned(record)
            .map_err(DomainErrorKind::into_error)?;
        if !record.holds(key) {
            return Err(DomainError::StaleSession);
        }
        record.register_subtitle_grant(source);
        record.set_subtitle_track(Some(grant_id.clone()));
        record.set_subtitle_selected_candidate(Some(remembered.as_ref().map_or_else(
            || format!("local:{grant_id}"),
            |choice| format!("{}:{}", choice.kind, choice.key),
        )));
        if let Some(choice) = remembered {
            self.remember_subtitle_choice(
                &record.account,
                &record.current_entry().entry_id,
                choice,
            )
            .await;
        }
        Ok(PickedSubtitleInfo {
            grant_id,
            file_name,
            format,
        })
    }
}

pub(crate) fn validate_and_decode_subtitle(
    picked: &PickedSubtitle,
) -> Result<(SubtitleFormat, String), DomainError> {
    let lower = picked.file_name.trim().to_ascii_lowercase();
    let format = if lower.ends_with(".srt") {
        SubtitleFormat::Srt
    } else if lower.ends_with(".vtt") {
        SubtitleFormat::Vtt
    } else {
        return Err(DomainError::SubtitleUnavailable);
    };
    let text = decode_limited_subtitle(&picked.bytes)?;
    Ok((format, text))
}

/// Size limit and text decoding shared by local and server subtitles.
pub(super) fn decode_limited_subtitle(bytes: &[u8]) -> Result<String, DomainError> {
    if bytes.is_empty() || bytes.len() > SUBTITLE_MAX_BYTES {
        return Err(DomainError::SubtitleUnavailable);
    }
    decode_subtitle_text(bytes).ok_or(DomainError::SubtitleUnavailable)
}

pub(crate) fn decode_subtitle_text(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        decode_utf16(&bytes[2..], true)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        decode_utf16(&bytes[2..], false)
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        decode_utf8_or_gb18030(&bytes[3..])
    } else {
        decode_utf8_or_gb18030(bytes)
    }
}

fn decode_utf8_or_gb18030(bytes: &[u8]) -> Option<String> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_owned()),
        Err(_) => {
            let (text, had_errors) = encoding_rs::GB18030.decode_without_bom_handling(bytes);
            (!had_errors).then(|| text.into_owned())
        }
    }
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| {
            if little_endian {
                u16::from_le_bytes(*chunk)
            } else {
                u16::from_be_bytes(*chunk)
            }
        })
        .collect();
    String::from_utf16(&units).ok()
}

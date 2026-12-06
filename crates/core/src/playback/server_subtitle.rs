//! `media.subtitle.fetch`: server subtitle matching and loading. Separate
//! from the local picker path; both end in `attach_subtitle`.

use std::sync::{Arc, atomic::Ordering};

use mypikpak_domain::{
    error::DomainError,
    playback::{
        PickedSubtitleInfo, ServerSubtitleInfo, ServerSubtitleMatch, SessionKey, SubtitleFormat,
    },
};

use super::{
    PlaybackService, SUBTITLE_FETCH_OPERATION,
    session::{DomainErrorKind, SessionRecord},
    tracks::decode_limited_subtitle,
};

/// Upper bound of matches kept per session; later server rows are dropped.
pub const SERVER_SUBTITLE_MATCH_LIMIT: usize = 32;

impl PlaybackService {
    /// Queries the server subtitle library for the current video. Runs without
    /// the session command lock so playback commands proceed meanwhile. An
    /// empty list is a normal result; hits whose extension the player cannot
    /// load are left out.
    pub async fn list_server_subtitles(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<Vec<ServerSubtitleInfo>, DomainError> {
        let (account, record) = self.subtitle_session(key, expected_session_id)?;
        let entry = record.current_entry();
        let (_, duration_ms) = record.position_and_duration();
        // MED-01: all three query parameters are mandatory.
        if duration_ms == 0 || entry.entry_name.trim().is_empty() {
            return Err(DomainError::SubtitleUnavailable);
        }
        let gcid = self.remote.content_id(&account, &entry.entry_id).await?;
        self.verify_subtitle_session(&record, key)?;
        let found = self
            .remote
            .server_subtitles(&account, &gcid, &entry.entry_name, duration_ms)
            .await?;
        let _command = record.command_lock.lock().await;
        self.verify_subtitle_session(&record, key)?;
        let matches: Vec<(String, ServerSubtitleMatch)> = found
            .into_iter()
            .filter(|found| SubtitleFormat::from_extension(&found.ext).is_some())
            .take(SERVER_SUBTITLE_MATCH_LIMIT)
            .map(|found| {
                let id = self.next_subtitle_grant_id.fetch_add(1, Ordering::Relaxed);
                (format!("match-{id}"), found)
            })
            .collect();
        let listed = matches
            .iter()
            .map(|(match_id, found)| ServerSubtitleInfo {
                match_id: match_id.clone(),
                name: found.name.clone(),
                ext: found.ext.clone(),
            })
            .collect();
        record.set_server_subtitles(matches);
        self.send_candidates_changed(&record, key);
        Ok(listed)
    }

    /// Fetches one listed match and loads it into the player. `match_id` is
    /// only valid for the session generation that listed it.
    pub async fn load_server_subtitle(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        match_id: &str,
    ) -> Result<PickedSubtitleInfo, DomainError> {
        let (_, record) = self.subtitle_session(key, expected_session_id)?;
        let found = record
            .server_subtitle(match_id)
            .ok_or(DomainError::InvalidInput)?;
        let generation = {
            let _command = record.command_lock.lock().await;
            self.verify_subtitle_session(&record, key)?;
            record.claim_subtitle_user_choice()
        };
        let fetcher = self
            .subtitle_fetcher
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let format =
            SubtitleFormat::from_extension(&found.ext).ok_or(DomainError::SubtitleUnavailable)?;
        let fetched = fetcher.fetch(&found).await?;
        self.verify_subtitle_session(&record, key)?;
        let text = decode_limited_subtitle(&fetched.bytes)?;
        let name = display_file_name(&found);
        self.attach_subtitle(
            &record,
            key,
            name.clone(),
            (format, text),
            generation,
            Some(super::ports::RememberedSubtitleChoice {
                kind: "server".into(),
                key: name,
            }),
        )
        .await
    }

    fn subtitle_session(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<(String, Arc<SessionRecord>), DomainError> {
        self.capability.require_enabled(SUBTITLE_FETCH_OPERATION)?;
        let (account, _) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        self.authorize_media_command(&record, key, &account)?;
        Ok((account, record))
    }

    fn verify_subtitle_session(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
    ) -> Result<(), DomainError> {
        self.still_owned(record)
            .map_err(DomainErrorKind::into_error)?;
        if !record.holds(key) {
            return Err(DomainError::StaleSession);
        }
        Ok(())
    }
}

/// The match name, carrying its extension exactly once.
fn display_file_name(found: &ServerSubtitleMatch) -> String {
    let suffix = format!(".{}", found.ext.to_ascii_lowercase());
    if found.name.to_ascii_lowercase().ends_with(&suffix) {
        found.name.clone()
    } else {
        format!("{}{suffix}", found.name)
    }
}

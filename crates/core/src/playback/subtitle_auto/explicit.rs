use mypikpak_domain::{
    error::DomainError,
    playback::{SessionKey, TrackKind},
};

use super::candidates::SubtitleCandidateKind;
use crate::playback::{PlaybackService, ports::RememberedSubtitleChoice};

impl PlaybackService {
    /// SUB-R2: explicit menu selection. Every branch is an explicit action:
    /// user authority, generation bump and a persisted remembered choice
    /// (local file picks persist nothing, SUB-R3).
    pub async fn select_subtitle_candidate(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        candidate_id: Option<String>,
    ) -> Result<(), DomainError> {
        let (record, account, _) = self.command_target(key, expected_session_id)?;
        self.authorize_owned_command(&record, key, &account)?;
        let Some(candidate_id) = candidate_id else {
            return self
                .select_track(key, expected_session_id, TrackKind::Subtitle, None)
                .await
                .map(|_| ());
        };
        let (source, id) = candidate_id
            .split_once(':')
            .ok_or(DomainError::InvalidInput)?;
        match source {
            "embedded"
                if record.current_state().tracks.iter().any(|track| {
                    track.track_id == id && track.kind == TrackKind::Subtitle && track.embedded
                }) =>
            {
                self.select_track(
                    key,
                    expected_session_id,
                    TrackKind::Subtitle,
                    Some(id.to_owned()),
                )
                .await?;
            }
            "local"
                if crate::shared::sync::lock(&record.core)
                    .ai_subtitle_grant
                    .as_deref()
                    == Some(id) =>
            {
                let grant_id = id.to_owned();
                self.select_ai_subtitle(&record, key, expected_session_id, &account, &grant_id)
                    .await?;
            }
            "local" if id.starts_with("local-sub-") => {
                let _command = self.lock_command(&record, key, &account).await?;
                let grant = crate::shared::sync::lock(&record.core)
                    .subtitle_grants
                    .iter()
                    .find(|grant| grant.grant_id == id)
                    .cloned()
                    .ok_or(DomainError::InvalidInput)?;
                record.claim_subtitle_user_choice();
                self.controller.load_subtitle(key, grant).await?;
                self.authorize_media_command(&record, key, &account)?;
                self.note_ai_last_choice(&account, &record.current_entry().entry_id, false);
                record.set_subtitle_track(Some(id.to_owned()));
                record.set_subtitle_selected_candidate(Some(candidate_id));
            }
            "server" => {
                self.load_server_subtitle(key, expected_session_id, id)
                    .await?;
            }
            "cloud" => {
                let (candidate, generation) = {
                    let _command = self.lock_command(&record, key, &account).await?;
                    let candidate = record
                        .subtitle_candidates()
                        .into_iter()
                        .find(|candidate| {
                            candidate.kind == SubtitleCandidateKind::Cloud && candidate.key == id
                        })
                        .ok_or(DomainError::InvalidInput)?;
                    (candidate, record.claim_subtitle_user_choice())
                };
                let decoded = match self.fetch_cloud_subtitle(&record, key, &candidate).await {
                    Ok(decoded) => decoded,
                    Err(super::cloud::CloudFetchError::Truncated) => {
                        self.note_truncated_cloud(&record, key, &candidate.key)
                            .await;
                        return Err(DomainError::SubtitleUnavailable);
                    }
                    Err(super::cloud::CloudFetchError::Unavailable) => {
                        return Err(DomainError::SubtitleUnavailable);
                    }
                };
                self.attach_subtitle(
                    &record,
                    key,
                    candidate.label,
                    decoded,
                    generation,
                    Some(RememberedSubtitleChoice {
                        kind: "cloud".into(),
                        key: candidate.key,
                    }),
                )
                .await?;
            }
            _ => return Err(DomainError::InvalidInput),
        }
        Ok(())
    }
}

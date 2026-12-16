use mypikpak_domain::{
    error::DomainError,
    playback::{
        SessionKey, SubtitleCandidates, SubtitleMenuGroup, SubtitleMenuItem, SubtitleMenuSource,
        SubtitleOrigin as MenuOrigin,
    },
};

use super::{
    candidates::{SubtitleCandidate, embedded_candidates},
    server::server_candidate,
};
use crate::playback::{PlaybackService, session::SubtitleOrigin};

impl PlaybackService {
    /// SUB-R2 menu data: every candidate grouped by source, with the
    /// authoritative selection state taken from the session record.
    pub async fn subtitle_candidates(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<SubtitleCandidates, DomainError> {
        let (account, _) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        let _command = record.command_lock.lock().await;
        self.authorize_media_command(&record, key, &account)?;
        self.still_owned(&record)
            .map_err(crate::playback::session::DomainErrorKind::into_error)?;
        let snapshot = {
            let core = crate::shared::sync::lock(&record.core);
            (
                core.state.clone(),
                core.subtitle_candidates.clone(),
                core.subtitle_selected_candidate.clone(),
                core.subtitle_candidate_notices.clone(),
                core.server_subtitles.clone(),
                core.subtitle_origin,
                core.subtitle_grants
                    .iter()
                    .filter(|grant| grant.grant_id.starts_with("local-sub-"))
                    .map(|grant| (grant.grant_id.clone(), grant.file_name.clone()))
                    .collect::<Vec<_>>(),
            )
        };
        let (state, cloud, selected, notices, servers, origin, local) = snapshot;
        let selected = selected.as_deref();

        let embedded: Vec<_> = embedded_candidates(&state.tracks)
            .iter()
            .map(|candidate| {
                item(
                    format!("embedded:{}", candidate.key),
                    candidate,
                    selected,
                    &notices,
                )
            })
            .collect();
        let cloud_items: Vec<_> = cloud
            .iter()
            .map(|candidate| {
                item(
                    format!("cloud:{}", candidate.key),
                    candidate,
                    selected,
                    &notices,
                )
            })
            .collect();
        let server_items: Vec<_> = servers
            .iter()
            .map(|(match_id, found)| {
                let candidate = server_candidate(found);
                let mut row = item(format!("server:{match_id}"), &candidate, selected, &notices);
                row.selected = selected == Some(&format!("server:{}", candidate.key));
                row.notice = None;
                row
            })
            .collect();

        Ok(SubtitleCandidates {
            groups: vec![
                group(SubtitleMenuSource::Embedded, embedded),
                group(SubtitleMenuSource::Cloud, cloud_items),
                group(SubtitleMenuSource::Server, server_items),
                group(
                    SubtitleMenuSource::Local,
                    local
                        .into_iter()
                        .map(|(id, label)| {
                            let candidate_id = format!("local:{id}");
                            SubtitleMenuItem {
                                selected: selected == Some(&candidate_id),
                                candidate_id,
                                label,
                                lang: None,
                                forced: false,
                                notice: None,
                            }
                        })
                        .collect(),
                ),
            ],
            origin: map_origin(origin),
        })
    }
}

fn group(source: SubtitleMenuSource, items: Vec<SubtitleMenuItem>) -> SubtitleMenuGroup {
    SubtitleMenuGroup { source, items }
}

fn item(
    candidate_id: String,
    candidate: &SubtitleCandidate,
    selected: Option<&str>,
    notices: &std::collections::HashMap<String, String>,
) -> SubtitleMenuItem {
    SubtitleMenuItem {
        selected: selected == Some(candidate_id.as_str()),
        candidate_id,
        label: candidate.label.clone(),
        lang: candidate.language.clone(),
        forced: candidate.forced,
        notice: if candidate.kind == super::SubtitleCandidateKind::Cloud {
            notices.get(&candidate.key).cloned()
        } else {
            None
        },
    }
}

fn map_origin(origin: SubtitleOrigin) -> MenuOrigin {
    match origin {
        SubtitleOrigin::Auto => MenuOrigin::Auto,
        SubtitleOrigin::User => MenuOrigin::User,
        SubtitleOrigin::Remembered => MenuOrigin::Remembered,
    }
}

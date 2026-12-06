use mypikpak_domain::playback::{
    ServerSubtitleMatch, SessionKey, SubtitleAutoKind, SubtitleFormat,
};

use super::selection_rank;
use crate::playback::{
    PlaybackService,
    session::{SessionRecord, SubtitleOrigin},
    tracks::decode_limited_subtitle,
};

use super::candidates::{SubtitleCandidate, SubtitleCandidateKind};

/// Stable remembered-choice key for a server match: its display name with the
/// extension exactly once (§10.9).
pub(super) fn display_file_name(found: &ServerSubtitleMatch) -> String {
    let suffix = format!(".{}", found.ext.to_ascii_lowercase());
    if found.name.to_ascii_lowercase().ends_with(&suffix) {
        found.name.clone()
    } else {
        format!("{}{suffix}", found.name)
    }
}

pub(super) fn server_candidate(found: &ServerSubtitleMatch) -> SubtitleCandidate {
    let label = display_file_name(found);
    SubtitleCandidate {
        kind: SubtitleCandidateKind::Server,
        key: label.clone(),
        label,
        language: None,
        forced: found.name.to_ascii_lowercase().contains("forced"),
        ff_index: None,
    }
}

impl PlaybackService {
    pub(super) async fn consider_server_candidates(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        generation_snapshot: u64,
        entry_name: &str,
        deferred_server: Option<&str>,
    ) {
        if !record.holds(key) {
            return;
        }
        let duration_ms = record.current_state().duration_ms;
        if duration_ms == 0 {
            self.diag.subtitle_auto_done(key);
            return;
        }
        let listed = match self.list_server_subtitles(key, &record.login_session).await {
            Ok(listed) => listed,
            Err(_) => {
                if record.holds(key) {
                    self.diag.subtitle_auto_done(key);
                }
                return;
            }
        };
        if !record.holds(key) {
            return;
        }
        if record.subtitle_auto_fence().0 != generation_snapshot {
            self.diag.subtitle_auto_done(key);
            return;
        }
        let current_rank = record.subtitle_auto_rank();
        let mut best: Option<(String, SubtitleCandidate, u8, SubtitleOrigin)> = None;
        for info in &listed {
            let Some(found) = record.server_subtitle(&info.match_id) else {
                continue;
            };
            let candidate = server_candidate(&found);
            if deferred_server == Some(candidate.key.as_str()) {
                best = Some((
                    info.match_id.clone(),
                    candidate,
                    0,
                    SubtitleOrigin::Remembered,
                ));
                break;
            }
            let rank = selection_rank(&candidate, entry_name, None, None);
            // Step 6 only covers paired cloud files; an unmatched server row is
            // not auto-selected (base step 7).
            if rank >= 14 {
                continue;
            }
            if current_rank
                .is_some_and(|current| !super::select::strictly_earlier_step(rank, current))
            {
                continue;
            }
            if best
                .as_ref()
                .is_none_or(|(_, _, current_rank, _)| rank < *current_rank)
            {
                best = Some((info.match_id.clone(), candidate, rank, SubtitleOrigin::Auto));
            }
        }
        if let Some((match_id, candidate, rank, origin)) = best
            && self.auto_fence_matches(record, key, generation_snapshot, rank)
            && let Some(found) = record.server_subtitle(&match_id)
            && let Some(fetcher) = self.subtitle_fetcher.as_ref()
            && let Ok(fetched) = fetcher.fetch(&found).await
            && let Some(format) = SubtitleFormat::from_extension(&found.ext)
            && let Ok(text) = decode_limited_subtitle(&fetched.bytes)
        {
            self.apply_auto_text(
                record,
                key,
                generation_snapshot,
                origin,
                rank,
                candidate.label,
                format,
                text,
                SubtitleAutoKind::Server,
                format!("server:{}", candidate.key),
            )
            .await;
        }
        if record.holds(key) {
            self.diag.subtitle_auto_done(key);
        }
    }
}

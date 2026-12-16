use mypikpak_domain::playback::{
    PlaybackEvent, PlaybackEventKind, SessionKey, SubtitleAutoKind, SubtitleFormat,
};

use super::{SubtitleCandidate, SubtitleCandidateKind, cloud::CloudFetchError};
use crate::playback::{
    PlaybackService,
    ports::SubtitleSource,
    session::{SessionRecord, SubtitleOrigin},
};

impl PlaybackService {
    /// Step 1 of the order: the remembered choice wins as soon as it is known.
    pub(super) async fn apply_remembered_off(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        generation_snapshot: u64,
    ) -> bool {
        let _command = record.command_lock.lock().await;
        if !self.auto_fence_matches(record, key, generation_snapshot, 0)
            || self
                .controller
                .select_track(key, mypikpak_domain::playback::TrackKind::Subtitle, None)
                .await
                .is_err()
        {
            return false;
        }
        let mut core = crate::shared::sync::lock(&record.core);
        core.subtitle_origin = SubtitleOrigin::Remembered;
        core.subtitle_auto_rank = Some(0);
        core.state.subtitle_track = None;
        core.subtitle_selected_candidate = None;
        true
    }

    pub(super) async fn apply_auto_candidate(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        generation_snapshot: u64,
        origin: SubtitleOrigin,
        rank: u8,
        candidate: &SubtitleCandidate,
    ) -> bool {
        if candidate.kind == SubtitleCandidateKind::Cloud {
            if !self.auto_fence_matches(record, key, generation_snapshot, rank) {
                return false;
            }
            let (format, text) = match self.fetch_cloud_subtitle(record, key, candidate).await {
                Ok(decoded) => decoded,
                Err(CloudFetchError::Truncated) => {
                    self.note_truncated_cloud(record, key, &candidate.key).await;
                    return false;
                }
                Err(CloudFetchError::Unavailable) => return false,
            };
            return self
                .apply_auto_text(
                    record,
                    key,
                    generation_snapshot,
                    origin,
                    rank,
                    candidate.label.clone(),
                    format,
                    text,
                    SubtitleAutoKind::Cloud,
                    format!("cloud:{}", candidate.key),
                )
                .await;
        }
        let _command = record.command_lock.lock().await;
        if !self.auto_fence_matches(record, key, generation_snapshot, rank) {
            return false;
        }
        if self
            .controller
            .select_track(
                key,
                mypikpak_domain::playback::TrackKind::Subtitle,
                Some(&candidate.key),
            )
            .await
            .is_err()
        {
            return false;
        }
        let mut core = crate::shared::sync::lock(&record.core);
        core.state.subtitle_track = Some(candidate.key.clone());
        core.subtitle_origin = origin;
        core.subtitle_auto_rank = Some(rank);
        core.subtitle_selected_candidate = Some(format!("embedded:{}", candidate.key));
        drop(core);
        self.send_auto_selected(
            record,
            key,
            SubtitleAutoKind::Embedded,
            candidate.label.clone(),
        );
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn apply_auto_text(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        generation_snapshot: u64,
        origin: SubtitleOrigin,
        rank: u8,
        label: String,
        format: SubtitleFormat,
        text: String,
        kind: SubtitleAutoKind,
        selected_key: String,
    ) -> bool {
        let _command = record.command_lock.lock().await;
        if !self.auto_fence_matches(record, key, generation_snapshot, rank) {
            return false;
        }
        let grant_id = format!(
            "auto-{}",
            self.next_subtitle_grant_id
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let source = SubtitleSource {
            grant_id: grant_id.clone(),
            file_name: label.clone(),
            format,
            text,
        };
        if self
            .controller
            .load_subtitle(key, source.clone())
            .await
            .is_err()
        {
            return false;
        }
        if !self.auto_fence_matches(record, key, generation_snapshot, rank) {
            return false;
        }
        record.register_subtitle_grant(source);
        record.set_subtitle_track(Some(grant_id));
        let mut core = crate::shared::sync::lock(&record.core);
        core.subtitle_origin = origin;
        core.subtitle_auto_rank = Some(rank);
        core.subtitle_selected_candidate = Some(selected_key);
        drop(core);
        self.send_auto_selected(record, key, kind, label);
        true
    }

    pub(super) fn auto_fence_matches(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        generation_snapshot: u64,
        rank: u8,
    ) -> bool {
        if !record.holds(key) || self.still_owned(record).is_err() {
            return false;
        }
        let core = crate::shared::sync::lock(&record.core);
        core.subtitle_selection_gen == generation_snapshot
            && core.subtitle_origin != SubtitleOrigin::User
            && core.subtitle_origin != SubtitleOrigin::Remembered
            && core
                .subtitle_auto_rank
                .is_none_or(|old| super::select::strictly_earlier_step(rank, old))
    }

    pub(super) fn send_auto_selected(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        kind: SubtitleAutoKind,
        label: String,
    ) {
        record.send_event(PlaybackEvent {
            session: key.clone(),
            kind: PlaybackEventKind::SubtitleAutoSelected { kind, label },
            state: None,
            position_ms: None,
            tracks: None,
            film: None,
        });
    }

    pub(in crate::playback) fn send_candidates_changed(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
    ) {
        record.send_event(PlaybackEvent {
            session: key.clone(),
            kind: PlaybackEventKind::SubtitleCandidatesChanged,
            state: None,
            position_ms: None,
            tracks: None,
            film: None,
        });
    }
}

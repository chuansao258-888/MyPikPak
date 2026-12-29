use std::sync::Arc;
use std::time::Duration;

use mypikpak_domain::playback::{MediaCategory, SessionKey, SubtitleAutoKind};

use super::{
    SubtitleCandidate, SubtitleCandidateKind, choose_subtitle, embedded_candidates,
    pair_cloud_candidates,
};
use crate::playback::{
    PlaybackService,
    session::{SessionRecord, SubtitleOrigin},
};

/// SUB-PR-3: the server-library query only runs after the video has dwelled.
const SERVER_DWELL: Duration = Duration::from_millis(crate::limits::SUBTITLE_SERVER_DWELL_MS);

impl PlaybackService {
    pub(in crate::playback) fn schedule_subtitle_auto(self: &Arc<Self>, key: SessionKey) {
        let Some(record) = self.slot(&key.window_label.0) else {
            return;
        };
        let mut task = crate::shared::sync::lock(&record.subtitle_auto_task);
        let core = crate::shared::sync::lock(&record.core);
        let pending = core.pending_key.as_ref() == Some(&key);
        if record.is_released()
            || task
                .as_ref()
                .is_some_and(|(generation, _)| *generation >= key.generation)
            || (!pending
                && (core.pending_key.is_some()
                    || core.generation != key.generation
                    || record.playback_id != key.playback_id
                    || core.film.items[core.film.index as usize].category != MediaCategory::Video))
        {
            return;
        }
        let generation_snapshot = core.subtitle_selection_gen.wrapping_add(u64::from(pending));
        drop(core);
        if let Some((_, previous)) = task.take() {
            previous.abort();
        }
        let service = Arc::clone(self);
        let task_record = Arc::clone(&record);
        let generation = key.generation;
        let handle = self.tasks.spawn(
            "playback.subtitle-auto",
            crate::shared::tasks::TaskScope::Global,
            async move {
                service
                    .run_subtitle_auto(task_record, key, generation_snapshot)
                    .await;
            },
        );
        *task = Some((generation, handle.abort_handle()));
    }

    async fn run_subtitle_auto(
        &self,
        record: Arc<SessionRecord>,
        key: SessionKey,
        generation_snapshot: u64,
    ) {
        let started = crate::shared::clock::monotonic_now();
        let (entry, state) = {
            let _command = record.command_lock.lock().await;
            if !record.holds(&key) || record.current_entry().category != MediaCategory::Video {
                return;
            }
            (record.current_entry(), record.current_state())
        };
        if entry.entry_id.is_shared() {
            return;
        }
        let mut candidates = embedded_candidates(&state.tracks);
        let local = self.local_film_source.as_ref().and_then(|source| {
            source.folder_film(
                &record.account,
                entry.parent_id.as_ref(),
                MediaCategory::Text,
            )
        });
        let siblings = match local {
            Some(folder) => folder.items,
            None => match self
                .film_source
                .siblings(
                    &record.account,
                    entry.parent_id.as_ref(),
                    MediaCategory::Text,
                    None,
                )
                .await
            {
                Ok(page) => page.items,
                Err(_) => Vec::new(),
            },
        };
        let cloud = pair_cloud_candidates(&entry.entry_name, &siblings);
        candidates.extend(cloud.iter().cloned());
        {
            let _command = record.command_lock.lock().await;
            if !record.holds(&key) {
                return;
            }
            let changed = !cloud.is_empty();
            record.set_subtitle_candidates(cloud);
            if changed {
                self.send_candidates_changed(&record, &key);
            }
        }

        // Step 1: remembered choice. A remembered server choice is resolved
        // after the dwell, once the server list exists.
        let remembered = if entry.entry_id.is_shared() {
            None
        } else if let Some(store) = self.subtitle_choice_store.as_ref() {
            let store = Arc::clone(store);
            let account = record.account.clone();
            let entry_id = entry.entry_id.clone();
            crate::tasks::spawn_blocking(move || store.get(&account, &entry_id).ok().flatten())
                .await
                .ok()
                .flatten()
        } else {
            None
        };
        let mut remembered_key = None;
        let mut deferred_server = None;
        if let Some(choice) = remembered {
            match choice.kind.as_str() {
                "off" => {
                    if self
                        .apply_remembered_off(&record, &key, generation_snapshot)
                        .await
                    {
                        self.send_auto_selected(
                            &record,
                            &key,
                            SubtitleAutoKind::Off,
                            "已关闭字幕".into(),
                        );
                    }
                }
                "embedded" => {
                    remembered_key = embedded_remembered(&candidates, &choice.key);
                }
                "server" => {
                    deferred_server = Some(choice.key);
                }
                "cloud"
                    if candidates
                        .iter()
                        .any(|c| c.kind == SubtitleCandidateKind::Cloud && c.key == choice.key) =>
                {
                    remembered_key = Some(choice.key);
                }
                _ => {}
            }
        }

        // Step 2: the switched selection, when it still matches the new video.
        let switched_key = record.take_switched_subtitle().and_then(|saved| {
            let (source, id) = saved.split_once(':')?;
            match source {
                "embedded" => embedded_remembered(&candidates, id),
                "cloud" => candidates
                    .iter()
                    .find(|candidate| {
                        candidate.kind == SubtitleCandidateKind::Cloud && candidate.key == id
                    })
                    .map(|candidate| candidate.key.clone()),
                _ => None,
            }
        });

        if record.subtitle_auto_fence().1 != SubtitleOrigin::Remembered
            && let Some(choice) = choose_subtitle(
                &candidates,
                &entry.entry_name,
                remembered_key.as_deref(),
                switched_key.as_deref(),
            )
        {
            let origin = if remembered_key.as_deref() == Some(choice.candidate.key.as_str()) {
                SubtitleOrigin::Remembered
            } else {
                SubtitleOrigin::Auto
            };
            let _ = self
                .apply_auto_candidate(
                    &record,
                    &key,
                    generation_snapshot,
                    origin,
                    choice.rank,
                    &choice.candidate,
                )
                .await;
        }

        tokio::time::sleep_until(started + SERVER_DWELL).await;
        self.consider_server_candidates(
            &record,
            &key,
            generation_snapshot,
            &entry.entry_name,
            deferred_server.as_deref(),
        )
        .await;
    }
}

fn embedded_remembered(candidates: &[SubtitleCandidate], key: &str) -> Option<String> {
    candidates
        .iter()
        .find(|candidate| {
            candidate.kind == SubtitleCandidateKind::Embedded
                && super::embedded_remember_key(candidate).as_deref() == Some(key)
        })
        .map(|candidate| candidate.key.clone())
}

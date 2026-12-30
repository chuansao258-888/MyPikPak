use std::sync::Arc;
use std::time::Duration;

use mypikpak_domain::{
    drive::EntryId,
    playback::{MediaCategory, MediaEntryRef, SessionKey, SubtitleAutoKind},
};

use super::{
    SubtitleCandidate, SubtitleCandidateKind, choose_subtitle, embedded_candidates,
    pair_cloud_candidates, session::CandidatesUpdate,
};
use crate::playback::{
    PlaybackService,
    ports::RememberedSubtitleChoice,
    session::{SessionRecord, SubtitleOrigin},
};

/// SUB-PR-3: the server-library query only runs after the video has dwelled.
const SERVER_DWELL: Duration = Duration::from_millis(crate::limits::SUBTITLE_SERVER_DWELL_MS);

impl PlaybackService {
    /// LC-144 (VWR-B19): re-pair cloud subtitles from the local index for every
    /// open video session of `account` whose folder is in `parents`. Never
    /// calls the provider or cancels the initial `subtitle_auto_task`.
    // reuse-ignore: re-pairs subtitles for open video sessions in changed folders; install_inner sets up neighbor prefetch
    pub fn folder_changed(self: &Arc<Self>, account: &str, parents: &[Option<EntryId>]) {
        if parents.is_empty() || self.local_film_source.is_none() {
            return;
        }
        let targets: Vec<(Arc<SessionRecord>, SessionKey)> = {
            let windows = crate::shared::sync::lock(&self.windows);
            windows
                .values()
                .filter_map(|slot| {
                    let record = &slot.record;
                    if record.is_released() || record.account != account {
                        return None;
                    }
                    let core = crate::shared::sync::lock(&record.core);
                    let entry = core.film.items.get(core.film.index as usize)?;
                    if entry.category != MediaCategory::Video
                        || entry.entry_id.is_shared()
                        || !parents.contains(&entry.parent_id)
                    {
                        return None;
                    }
                    Some((Arc::clone(record), record.key_with(core.generation)))
                })
                .collect()
        };
        for (record, key) in targets {
            let service = Arc::clone(self);
            self.tasks.spawn(
                "playback.subtitle-refresh",
                crate::shared::tasks::TaskScope::Global,
                async move {
                    service.refresh_subtitle_folder(record, key).await;
                },
            );
        }
    }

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

    /// None: the local index does not know the folder, and the provider may not be asked.
    async fn read_folder_cloud_candidates(
        &self,
        account: &str,
        entry: &MediaEntryRef,
        allow_provider: bool,
    ) -> Option<Vec<SubtitleCandidate>> {
        let local = if let Some(source) = self.local_film_source.as_ref() {
            let source = Arc::clone(source);
            let account = account.to_owned();
            let parent_id = entry.parent_id.clone();
            crate::tasks::spawn_blocking(move || {
                source.folder_film(&account, parent_id.as_ref(), MediaCategory::Text)
            })
            .await
            .ok()
            .flatten()
        } else {
            None
        };
        let siblings = match local {
            Some(folder) => folder.items,
            None if allow_provider => match self
                .film_source
                .siblings(account, entry.parent_id.as_ref(), MediaCategory::Text, None)
                .await
            {
                Ok(page) => page.items,
                Err(_) => Vec::new(),
            },
            None => return None,
        };
        Some(pair_cloud_candidates(&entry.entry_name, &siblings))
    }

    async fn load_remembered_choice(
        &self,
        record: &SessionRecord,
        entry: &MediaEntryRef,
    ) -> Option<RememberedSubtitleChoice> {
        if entry.entry_id.is_shared() {
            return None;
        }
        let store = self.subtitle_choice_store.as_ref()?;
        let store = Arc::clone(store);
        let account = record.account.clone();
        let entry_id = entry.entry_id.clone();
        crate::tasks::spawn_blocking(move || store.get(&account, &entry_id).ok().flatten())
            .await
            .ok()
            .flatten()
    }

    // reuse-ignore: re-pairs local cloud subtitles on folder change; consider_server_candidates queries the server library
    async fn refresh_subtitle_folder(&self, record: Arc<SessionRecord>, key: SessionKey) {
        let entry = {
            let _command = record.command_lock.lock().await;
            if !record.holds(&key) {
                return;
            }
            let entry = record.current_entry();
            if entry.category != MediaCategory::Video || entry.entry_id.is_shared() {
                return;
            }
            entry
        };
        let candidates_gen = record.next_subtitle_candidates_gen();
        let Some(cloud) = self
            .read_folder_cloud_candidates(&record.account, &entry, false)
            .await
        else {
            return;
        };
        {
            let _command = record.command_lock.lock().await;
            if !record.holds(&key) {
                return;
            }
            match record.apply_subtitle_candidates(candidates_gen, cloud.clone()) {
                CandidatesUpdate::Applied => {
                    self.send_candidates_changed(&record, &key);
                }
                CandidatesUpdate::Unchanged | CandidatesUpdate::Stale => return,
            }
        }
        let remembered_key = self
            .load_remembered_choice(&record, &entry)
            .await
            .filter(|choice| {
                choice.kind == "cloud" && cloud.iter().any(|candidate| candidate.key == choice.key)
            })
            .map(|choice| choice.key);
        let Some(choice) =
            choose_subtitle(&cloud, &entry.entry_name, remembered_key.as_deref(), None)
        else {
            return;
        };
        let origin = if remembered_key.as_deref() == Some(choice.candidate.key.as_str()) {
            SubtitleOrigin::Remembered
        } else {
            SubtitleOrigin::Auto
        };
        let generation_snapshot = record.subtitle_auto_fence().0;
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
        let candidates_gen = record.next_subtitle_candidates_gen();
        let mut cloud = self
            .read_folder_cloud_candidates(&record.account, &entry, true)
            .await
            .unwrap_or_default();
        {
            let _command = record.command_lock.lock().await;
            if !record.holds(&key) {
                return;
            }
            match record.apply_subtitle_candidates(candidates_gen, cloud.clone()) {
                CandidatesUpdate::Applied => {
                    if !cloud.is_empty() {
                        self.send_candidates_changed(&record, &key);
                    }
                }
                CandidatesUpdate::Stale => {
                    cloud = record.subtitle_candidates();
                }
                CandidatesUpdate::Unchanged => {}
            }
        }
        candidates.extend(cloud.iter().cloned());

        // Step 1: remembered choice. A remembered server choice is resolved
        // after the dwell, once the server list exists.
        let remembered = self.load_remembered_choice(&record, &entry).await;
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

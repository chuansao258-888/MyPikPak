//! LUP-B17/B33 and wire §9: the folders views, the 500 ms flush and the
//! failure pages. The source path never leaves Rust.

use mypikpak_domain::{error::DomainError, transfers::UploadFolderJobState};

use super::FolderJobRuntime;
use crate::transfers::{
    engine::core::{Engine, EngineCommand},
    ports::UploadFolderFailure,
    store_call::store_call,
    views::{
        UploadFolderJobView, UploadFolderJobViewState, UploadFolderTotalView, UploadFoldersView,
        UploadPaceView,
    },
};

impl Engine {
    /// LUP-B33: mark a job changed and arm the one 500 ms flush timer.
    // reuse-ignore: marks a job dirty and arms the flush timer; distinct from the retry timer (shared timer vocabulary only)
    pub(in crate::transfers) fn mark_job_dirty(&mut self, job_id: &str) {
        self.folders_dirty.insert(job_id.to_string());
        let Some(epoch) = self.current.as_ref().map(|current| current.epoch) else {
            return;
        };
        if self.folders_flush_pending {
            return;
        }
        self.folders_flush_pending = true;
        let revision = self.folders_revision;
        let tx = self.commands.clone();
        self.spawns.spawn(
            "transfer.upload-folders-flush",
            crate::shared::tasks::TaskScope::Global,
            async move {
                crate::shared::retry::sleep_ms(crate::limits::UPLOAD_FOLDERS_FLUSH_MS).await;
                let _ = tx.send(EngineCommand::FlushUploadFolders { epoch, revision });
            },
        );
    }

    pub(in crate::transfers) fn folders_view(&self) -> UploadFoldersView {
        let active = self.active_folder_jobs();
        let mut views: Vec<_> = self
            .folder_jobs
            .values()
            .map(|job| job_view(job, active.contains(job.record.job_id.as_str())))
            .collect();
        views.sort_by_key(|job| job.position);
        UploadFoldersView {
            revision: self.folders_revision,
            jobs: views,
            pace: UploadPaceView::default(),
            total: self.folders_total_view(),
        }
    }

    /// The 500 ms flush (B33) and the same-frame flush of a user control.
    // reuse-ignore: flushes coalesced folders events; distinct from the emitter it calls (shared vocabulary only)
    pub(in crate::transfers) fn flush_folders(&mut self) {
        self.folders_flush_pending = false;
        if self.folders_dirty.is_empty() && self.folders_removed.is_empty() {
            return;
        }
        let now = self.clock.now_ms();
        let mut changed: Vec<UploadFolderJobView> = Vec::new();
        let mut dirty: Vec<String> = self.folders_dirty.drain().collect();
        dirty.sort();
        let active = self.active_folder_jobs();
        for job_id in dirty {
            let Some(job) = self.folder_jobs.get_mut(&job_id) else {
                continue;
            };
            let (from_ms, from_bytes) = job.speed_window;
            if now.saturating_sub(from_ms) >= 1000 {
                job.speed_bps = job
                    .record
                    .bytes_done
                    .saturating_sub(from_bytes)
                    .saturating_mul(1000)
                    / now.saturating_sub(from_ms).max(1);
                job.speed_window = (now, job.record.bytes_done);
            }
            changed.push(job_view(job, active.contains(job_id.as_str())));
        }
        changed.sort_by_key(|job| job.position);
        let removed = std::mem::take(&mut self.folders_removed);
        let total = self.folders_total_view();
        self.record_speed_sample(now, total.bytes_done);
        let total = self.with_time_left(total, now);
        self.emit_folders(changed, removed, total);
    }

    pub(super) fn active_folder_jobs(&self) -> std::collections::HashSet<String> {
        let mut active: std::collections::HashSet<_> = self
            .job_of_task
            .iter()
            .filter(|(id, _)| {
                self.tasks.get(*id).is_some_and(|task| {
                    matches!(
                        task.task.state,
                        mypikpak_domain::transfers::TransferState::Running
                            | mypikpak_domain::transfers::TransferState::Pausing
                    )
                })
            })
            .map(|(_, job)| job.clone())
            .collect();
        active.extend(
            [&self.feeding_job, &self.checking_job]
                .into_iter()
                .flatten()
                .map(|run| run.job_id.clone()),
        );
        active
    }

    fn folders_total_view(&self) -> UploadFolderTotalView {
        let mut total = UploadFolderTotalView::default();
        let mut files_total_known = true;
        let mut bytes_total_known = true;
        let mut files_total = 0_u64;
        let mut bytes_total = 0_u64;
        for job in self.folder_jobs.values() {
            total.folders_total += 1;
            if job.record.state == UploadFolderJobState::Done {
                total.folders_done += 1;
            }
            total.files_done += job.record.files_done + job.record.files_skipped;
            total.files_failed += job.files_failed;
            total.bytes_done += job.record.bytes_done;
            match (job.record.files_total, job.record.bytes_total) {
                (Some(files), Some(bytes)) => {
                    files_total += files;
                    bytes_total += bytes;
                }
                _ => {
                    files_total_known = false;
                    bytes_total_known = false;
                }
            }
        }
        total.files_total = files_total_known.then_some(files_total);
        total.bytes_total = bytes_total_known.then_some(bytes_total);
        total
    }

    fn record_speed_sample(&mut self, now: u64, bytes_done: u64) {
        self.folders_speed_samples.push_back((now, bytes_done));
        let horizon = now.saturating_sub(crate::limits::UPLOAD_FOLDERS_SPEED_WINDOW_MS);
        while self
            .folders_speed_samples
            .front()
            .is_some_and(|(at, _)| *at < horizon)
        {
            self.folders_speed_samples.pop_front();
        }
    }

    /// Wire §9: speed from the last 5 min; time left not before 1 min passed.
    // reuse-ignore: computes speed/time-left from the sample window; name overlap with the window constant only
    fn with_time_left(&self, mut total: UploadFolderTotalView, now: u64) -> UploadFolderTotalView {
        let Some(&(first_ms, first_bytes)) = self.folders_speed_samples.front() else {
            return total;
        };
        let span = now.saturating_sub(first_ms);
        if span == 0 {
            return total;
        }
        let bytes = total.bytes_done.saturating_sub(first_bytes);
        total.speed_bps = bytes.saturating_mul(1000) / span;
        if span >= crate::limits::UPLOAD_FOLDERS_ETA_MIN_MS
            && total.speed_bps > 0
            && let Some(bytes_total) = total.bytes_total
        {
            total.seconds_left =
                Some(bytes_total.saturating_sub(total.bytes_done) / total.speed_bps.max(1));
        }
        total
    }

    pub(in crate::transfers) async fn folders_snapshot(
        &mut self,
        expected: &str,
    ) -> Result<UploadFoldersView, DomainError> {
        self.ensure_session(expected).await?;
        let mut view = self.folders_view();
        let now = self.clock.now_ms();
        self.record_speed_sample(now, view.total.bytes_done);
        view.total = self.with_time_left(view.total, now);
        Ok(view)
    }

    pub(in crate::transfers) async fn folder_failures(
        &mut self,
        expected: &str,
        job_id: &str,
        cursor: Option<String>,
    ) -> Result<(Vec<UploadFolderFailure>, Option<String>), DomainError> {
        self.ensure_session(expected).await?;
        let (_, account) = self.fence(expected, None)?;
        // F12: a foreign or unknown job answers an empty page.
        if self
            .folder_jobs
            .get(job_id)
            .is_none_or(|job| job.record.account != account)
        {
            return Ok((Vec::new(), None));
        }
        let limit = crate::limits::UPLOAD_FOLDER_FAILURES_PAGE;
        let page = store_call(&self.store, {
            let account = account.clone();
            let job_id = job_id.to_string();
            let cursor = cursor.clone();
            move |store| {
                store.read_upload_folder_failures(&account, &job_id, cursor.as_deref(), limit)
            }
        })
        .await?;
        let next_cursor = (page.len() as u32 == limit)
            .then(|| page.last().map(|row| row.item_key.clone()))
            .flatten();
        Ok((page, next_cursor))
    }
}

// reuse-ignore: builds a job view from a runtime; name overlap with the view struct only
fn job_view(job: &FolderJobRuntime, active: bool) -> UploadFolderJobView {
    let record = &job.record;
    let state = match record.state {
        UploadFolderJobState::Counting => UploadFolderJobViewState::Counting,
        UploadFolderJobState::Running => {
            if active {
                UploadFolderJobViewState::Running
            } else {
                UploadFolderJobViewState::Waiting
            }
        }
        UploadFolderJobState::Paused => UploadFolderJobViewState::Paused,
        UploadFolderJobState::Stopped => UploadFolderJobViewState::Stopped,
        UploadFolderJobState::Done => UploadFolderJobViewState::Done,
    };
    UploadFolderJobView {
        job_id: record.job_id.clone(),
        position: record.position,
        name: record.display_name.clone(),
        target_folder_id: record.target.clone(),
        target_label: record.target_label.clone(),
        state,
        reason: record.reason.clone(),
        files_total: record.files_total,
        bytes_total: record.bytes_total,
        files_done: record.files_done + record.files_skipped,
        bytes_done: record.bytes_done,
        files_failed: job.files_failed,
        files_skipped: record.files_skipped,
        speed_bps: job.speed_bps,
        created_at_ms: record.created_at,
        completed_at_ms: record.completed_at,
    }
}

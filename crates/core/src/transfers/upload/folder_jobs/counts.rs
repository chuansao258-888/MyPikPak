//! Deferred source counts and admission limits.

use mypikpak_domain::transfers::UploadFolderJobState;

use crate::transfers::{
    engine::core::{Engine, EngineCommand},
    state::stable_code,
    store_call::store_call,
};

impl Engine {
    /// LUP-B10: count progress of a grant (dialog open) or a job (restart).
    // reuse-ignore: applies count progress; distinct from the scan emitter it calls (shared vocabulary only)
    pub(in crate::transfers) async fn handle_scan_progress(
        &mut self,
        key: super::FolderScanKey,
        files: u64,
        bytes: u64,
        done: bool,
        error: Option<String>,
    ) {
        use super::FolderScanKey::{Grant, Job};
        let (grant_id, job_id, retry) = match &key {
            Grant(grant) => (
                Some(grant.clone()),
                self.scan_pending.get(grant).cloned(),
                false,
            ),
            Job { id, epoch, retry } => {
                if self.current.as_ref().map(|current| current.epoch) != Some(*epoch) {
                    return;
                }
                (None, Some(id.clone()), *retry)
            }
        };
        if let Some(grant) = grant_id {
            // The dialog listens even before the job exists.
            self.emit_folder_scan(grant.clone(), files, bytes, done);
            // F13: keep the last count per grant until the job registers.
            if job_id.is_none() {
                self.scan_last.insert(grant, (files, bytes, done));
            }
        }
        let Some(job_id) = job_id else {
            return;
        };
        let Some(job) = self.folder_jobs.get(&job_id) else {
            return;
        };
        let reason = job.record.reason.as_deref();
        if matches!(reason, Some("cancelled" | "target_parent_deleted"))
            || (retry && reason != Some("folder_too_large"))
        {
            return;
        }
        if let Some(error) = error {
            // LUPB3-3: the comparison can end a job before its count ends.
            if job.record.state == UploadFolderJobState::Done {
                return;
            }
            let reason = if retry { "folder_too_large" } else { &error };
            self.stop_job(&job_id, reason).await;
            return;
        }
        if !done {
            return;
        }
        if let Grant(grant) = &key {
            self.scan_pending.remove(grant);
            self.scan_last.remove(grant);
        }
        self.apply_scan_done(&job_id, files, bytes, retry).await;
    }

    /// Apply a finished count only after the store commits it.
    // reuse-ignore: persists source scan totals and checks the drop limit; final comparison uses a new source/cloud walk
    pub(super) async fn apply_scan_done(
        &mut self,
        job_id: &str,
        files: u64,
        bytes: u64,
        retry: bool,
    ) {
        let Some(record) = self.folder_jobs.get(job_id).map(|job| job.record.clone()) else {
            return;
        };
        if record.state == UploadFolderJobState::Done
            || matches!(
                record.reason.as_deref(),
                Some("cancelled" | "target_parent_deleted")
            )
            || (!retry && record.reason.as_deref() == Some("folder_too_large"))
        {
            return;
        }
        let loose = store_call(&self.store, {
            let account = record.account.clone();
            let request = record.request_id.clone();
            move |store| store.count_loose_uploads_in_drop(&account, &request)
        })
        .await;
        let Ok(loose) = loose else {
            self.stop_job(job_id, "storage_failed").await;
            return;
        };
        if !self.enforce_drop_limit(&record, files, loose).await {
            return;
        }
        let persisted = self
            .write_folder_store({
                let account = record.account.clone();
                let job_id = job_id.to_string();
                move |store| store.record_upload_folder_scan(&account, &job_id, files, bytes)
            })
            .await;
        if persisted.is_err() {
            self.stop_job(job_id, "storage_failed").await;
            return;
        }
        if let Some(job) = self.folder_jobs.get_mut(job_id) {
            job.record.files_total = Some(files);
            job.record.bytes_total = Some(bytes);
            if job.record.state == UploadFolderJobState::Counting {
                job.record.state = UploadFolderJobState::Running;
            }
        }
        if retry && self.resume_folder_job(job_id).await.is_err() {
            self.stop_job(job_id, "storage_failed").await;
            return;
        }
        self.mark_job_dirty(job_id);
        self.after_job_file().await;
    }

    async fn enforce_drop_limit(
        &mut self,
        record: &mypikpak_domain::transfers::UploadFolderJobRecord,
        files: u64,
        loose: u64,
    ) -> bool {
        let limit = mypikpak_domain::limits::UPLOAD_JOB_MAX_FILES as u64;
        let mut total = loose.saturating_add(files);
        let mut eligible = vec![(record.position, record.job_id.clone(), files)];
        for job in self.folder_jobs.values().filter(|job| {
            job.record.request_id == record.request_id
                && job.record.job_id != record.job_id
                && !matches!(
                    job.record.reason.as_deref(),
                    Some("folder_too_large" | "cancelled")
                )
        }) {
            let Some(count) = job.record.files_total else {
                continue;
            };
            total = total.saturating_add(count);
            if job.record.state != UploadFolderJobState::Done {
                eligible.push((job.record.position, job.record.job_id.clone(), count));
            }
        }
        if total <= limit {
            return true;
        }
        eligible.sort_by_key(|(position, _, _)| std::cmp::Reverse(*position));
        for (_, job_id, count) in eligible {
            self.stop_job(&job_id, "folder_too_large").await;
            if job_id == record.job_id {
                return false;
            }
            total = total.saturating_sub(count);
            if total <= limit {
                return true;
            }
        }
        false
    }

    /// The core-side count of a `counting` job after a restart (no platform
    /// scan is running for it).
    // reuse-ignore: spawns the core count of a counting job; distinct from the retry timer (shared spawn vocabulary only)
    pub(in crate::transfers) fn spawn_folder_count(&mut self, job_id: String) {
        let Some((assembly, job)) = self
            .upload
            .clone()
            .zip(self.folder_jobs.get(&job_id).map(|job| job.record.clone()))
        else {
            return;
        };
        let Some(epoch) = self.current.as_ref().map(|current| current.epoch) else {
            return;
        };
        let tx = self.commands.clone();
        let key = super::FolderScanKey::Job {
            id: job_id,
            epoch,
            retry: job.reason.as_deref() == Some("folder_too_large"),
        };
        self.spawns.spawn(
            "transfer.upload-folder-count",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let (files, bytes, error) =
                    match assembly.source.count_folder(&job.source_root).await {
                        Ok(count) => (count.files, count.bytes, None),
                        Err(error) => (0, 0, Some(stable_code(error).to_string())),
                    };
                let _ = tx.send(EngineCommand::UploadFolderScanProgress {
                    key,
                    files,
                    bytes,
                    done: true,
                    error,
                });
            },
        );
    }
}

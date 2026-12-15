//! SCRX R2: one long-lived background task per account. It drains `pending`
//! subtitle jobs serially and stops when the queue is empty, waking on new
//! work instead of polling.

use super::super::ports::{
    CloudEntry, CloudWritePort, LibraryStore, StagingPort, SubtitleJob, SubtitleJobState,
    SubtitleJobUpdate,
};
use super::sources::{PickedSubtitle, SubtitleQuery, SubtitleSourcePort};
use crate::library::write::upload_one::upload_one;
use mypikpak_domain::error::DomainError;
use std::{sync::Arc, time::Duration};
use tokio::sync::{Notify, watch};

const SUBTITLE_EXTENSIONS: [&str; 4] = ["srt", "ass", "ssa", "vtt"];
/// SCRX R2: give up after three attempts.
const MAX_ATTEMPTS: u32 = 3;

fn is_subtitle(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SUBTITLE_EXTENSIONS
        .iter()
        .any(|ext| lower.ends_with(&format!(".{ext}")))
}

fn has_subtitle(entries: &[CloudEntry]) -> Option<&CloudEntry> {
    entries
        .iter()
        .find(|entry| !entry.folder && is_subtitle(&entry.name))
}

fn backoff(attempts: u32) -> Duration {
    // 0.5 s, 1 s before the final attempt; short because it runs per work.
    Duration::from_millis(500 * (1 << attempts.saturating_sub(1)))
}

pub struct SubtitleWorker {
    store: Arc<dyn LibraryStore>,
    sources: Arc<dyn SubtitleSourcePort>,
    cloud: Arc<dyn CloudWritePort>,
    staging: Arc<dyn StagingPort>,
    session: String,
    account: String,
}

impl SubtitleWorker {
    pub fn new(
        store: Arc<dyn LibraryStore>,
        sources: Arc<dyn SubtitleSourcePort>,
        cloud: Arc<dyn CloudWritePort>,
        staging: Arc<dyn StagingPort>,
        session: String,
        account: String,
    ) -> Self {
        Self {
            store,
            sources,
            cloud,
            staging,
            session,
            account,
        }
    }

    /// SCRX R2: crash recovery + drain the whole queue. Returns when idle.
    pub async fn drain(&self) -> Result<(), DomainError> {
        self.store.subtitle_reset_running(&self.account)?;
        while self.process_next().await? {}
        Ok(())
    }

    /// Process the oldest pending job. `Ok(false)` when the queue is empty.
    pub async fn process_next(&self) -> Result<bool, DomainError> {
        let Some(job) = self.store.subtitle_next_pending(&self.account)? else {
            return Ok(false);
        };
        let entries = match self.cloud.list(&self.session, &job.folder_id).await {
            Ok(entries) => entries,
            Err(error) => {
                self.fail(&job, error).await?;
                return Ok(true);
            }
        };
        // SCRX-S1: a folder that already holds a subtitle file is done.
        if has_subtitle(&entries).is_some() {
            self.set(
                &job.folder_id,
                SubtitleJobState::Done,
                Some("existing"),
                None,
                job.attempts,
                None,
            )?;
            return Ok(true);
        }
        let metadata = match self.store.work_metadata(&self.account, &job.folder_id) {
            Ok(metadata) => metadata,
            Err(DomainError::DriveNotFound) => {
                self.set(
                    &job.folder_id,
                    SubtitleJobState::None,
                    None,
                    None,
                    job.attempts,
                    None,
                )?;
                return Ok(true);
            }
            Err(error) => {
                self.fail(&job, error).await?;
                return Ok(true);
            }
        };
        let code = metadata.code.trim().to_owned();
        // SCRX R15: a work without a code cannot be searched; nothing to do.
        if code.is_empty() {
            self.set(
                &job.folder_id,
                SubtitleJobState::None,
                None,
                None,
                job.attempts,
                None,
            )?;
            return Ok(true);
        }
        let Some(main) = self.store.main_video(&self.account, &job.folder_id)? else {
            self.set(
                &job.folder_id,
                SubtitleJobState::None,
                None,
                None,
                job.attempts,
                None,
            )?;
            return Ok(true);
        };
        let duration_ms = metadata
            .runtime_min
            .map(|minutes| u64::from(minutes) * 60_000);
        let query = SubtitleQuery {
            account: &self.account,
            code: &code,
            video_name: &main.name,
            content_hash: main.content_hash.as_deref(),
            duration_ms,
        };
        match self.sources.find(query).await {
            Ok(Some(pick)) => self.save_pick(&job, &entries, &main.name, pick).await,
            Ok(None) => {
                self.set(
                    &job.folder_id,
                    SubtitleJobState::None,
                    None,
                    None,
                    job.attempts,
                    None,
                )?;
                Ok(true)
            }
            Err(error) => {
                self.fail(&job, error).await?;
                Ok(true)
            }
        }
    }

    async fn save_pick(
        &self,
        job: &SubtitleJob,
        entries: &[CloudEntry],
        video_name: &str,
        pick: PickedSubtitle,
    ) -> Result<bool, DomainError> {
        let name = pick.file_name(video_name);
        // SCRX R3: the final name is the upload name; an existing copy is done.
        if entries
            .iter()
            .any(|entry| !entry.folder && entry.name.eq_ignore_ascii_case(&name))
        {
            self.set(
                &job.folder_id,
                SubtitleJobState::Done,
                Some(&pick.source),
                Some(&pick.lang),
                job.attempts,
                None,
            )?;
            return Ok(true);
        }
        let upload = upload_one(
            self.staging.as_ref(),
            self.cloud.as_ref(),
            &self.account,
            &self.session,
            &job.folder_id,
            &name,
            pick.bytes,
        )
        .await;
        match upload {
            Ok(_) => {
                self.set(
                    &job.folder_id,
                    SubtitleJobState::Done,
                    Some(&pick.source),
                    Some(&pick.lang),
                    job.attempts,
                    None,
                )?;
            }
            Err(error) => {
                self.fail(job, error).await?;
            }
        }
        Ok(true)
    }

    async fn fail(&self, job: &SubtitleJob, error: DomainError) -> Result<(), DomainError> {
        let attempts = job.attempts.saturating_add(1);
        let code = crate::transfers::stable_code(error);
        if attempts >= MAX_ATTEMPTS {
            self.set(
                &job.folder_id,
                SubtitleJobState::Failed,
                None,
                None,
                attempts,
                Some(code),
            )
        } else {
            // Re-queue at the tail with backoff before its next turn (R2).
            self.set(
                &job.folder_id,
                SubtitleJobState::Pending,
                None,
                None,
                attempts,
                Some(code),
            )?;
            tokio::time::sleep(backoff(attempts)).await;
            Ok(())
        }
    }

    fn set(
        &self,
        folder: &str,
        state: SubtitleJobState,
        source: Option<&str>,
        lang: Option<&str>,
        attempts: u32,
        error_code: Option<&str>,
    ) -> Result<(), DomainError> {
        self.store.subtitle_set(
            &self.account,
            folder,
            &SubtitleJobUpdate {
                state,
                source,
                lang,
                attempts,
                error_code,
            },
            self.store.now_ms(),
        )
    }

    /// Desktop entry point: recover, drain, then wait for new work or cancel.
    /// Dropping the cancel sender stops the task (session switch, R2).
    pub async fn run(self: Arc<Self>, mut cancel: watch::Receiver<()>, wake: Arc<Notify>) {
        self.settle().await;
        loop {
            tokio::select! {
                _ = cancel.changed() => return,
                _ = wake.notified() => self.settle().await,
            }
        }
    }

    async fn settle(&self) {
        if self.drain().await.is_err() {
            // A store failure must not kill the long-lived task; the next
            // wake retries the queue.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_extension_detection_is_case_insensitive() {
        assert!(is_subtitle("movie.srt"));
        assert!(is_subtitle("movie.ASS"));
        assert!(is_subtitle("a.vtt"));
        assert!(!is_subtitle("movie.srt.txt"));
        assert!(!is_subtitle("movie.mp4"));
    }
}

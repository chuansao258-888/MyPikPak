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
use std::sync::Arc;
use tokio::sync::{Notify, mpsc::UnboundedSender, watch};

const SUBTITLE_EXTENSIONS: [&str; 4] = ["srt", "ass", "ssa", "vtt"];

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

pub struct SubtitleWorker {
    store: Arc<dyn LibraryStore>,
    sources: Arc<dyn SubtitleSourcePort>,
    cloud: Arc<dyn CloudWritePort>,
    staging: Arc<dyn StagingPort>,
    session: String,
    account: String,
    /// LIB-B38: the library write lock is taken per job, so an organize group
    /// holds it only while that group moves.
    writes: Arc<tokio::sync::Mutex<()>>,
    events: UnboundedSender<SubtitleJob>,
    terminal: Arc<crate::library::terminal::TerminalReports>,
    counts: std::sync::Mutex<SubtitleCounts>,
    drain_lock: tokio::sync::Mutex<()>,
}

impl SubtitleWorker {
    pub fn new(
        store: Arc<dyn LibraryStore>,
        sources: Arc<dyn SubtitleSourcePort>,
        cloud: Arc<dyn CloudWritePort>,
        staging: Arc<dyn StagingPort>,
        session: String,
        account: String,
        writes: Arc<tokio::sync::Mutex<()>>,
    ) -> Self {
        let (events, _) = tokio::sync::mpsc::unbounded_channel();
        Self {
            store,
            sources,
            cloud,
            staging,
            session,
            account,
            writes,
            events,
            terminal: Default::default(),
            counts: Default::default(),
            drain_lock: Default::default(),
        }
    }

    pub fn with_events(mut self, events: UnboundedSender<SubtitleJob>) -> Self {
        self.events = events;
        self
    }

    pub fn with_terminal(
        mut self,
        terminal: Arc<crate::library::terminal::TerminalReports>,
    ) -> Self {
        self.terminal = terminal;
        self
    }

    /// SCRX R2: crash recovery + drain the whole queue. Returns when idle.
    pub async fn drain(&self) -> Result<(), DomainError> {
        let _drain = self.drain_lock.lock().await;
        let store = Arc::clone(&self.store);
        let account = self.account.clone();
        crate::shared::store_call::store_call(move || store.subtitle_reset_running(&account))
            .await?;
        while self.process_next().await? {}
        let counts = std::mem::take(&mut *crate::shared::sync::lock(&self.counts));
        counts.report(&self.terminal);
        Ok(())
    }

    /// Process the oldest pending job. `Ok(false)` when the queue is empty.
    /// LIB-B38 ruling: the library write lock is taken only around the second
    /// listing and the upload, never over a site look-up or a pause.
    pub async fn process_next(&self) -> Result<bool, DomainError> {
        let store = Arc::clone(&self.store);
        let account = self.account.clone();
        let Some(job) =
            crate::shared::store_call::store_call(move || store.subtitle_claim_next(&account))
                .await?
        else {
            return Ok(false);
        };
        self.emit(job.clone());
        let metadata = match self.store.work_metadata(&self.account, &job.folder_id) {
            Ok(metadata) => metadata,
            Err(DomainError::DriveNotFound) => {
                self.none(&job).await?;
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
            self.none(&job).await?;
            return Ok(true);
        }
        let Some(main) = self.store.main_video(&self.account, &job.folder_id)? else {
            self.none(&job).await?;
            return Ok(true);
        };
        // SCRX-CR-8: the subtitle sits next to the main video, which may be one
        // folder deep; that parent folder is both target and detection folder.
        let target = main.parent_id.as_str();
        let entries = match self.cloud.list(&self.session, target).await {
            Ok(entries) => entries,
            Err(error) if error.is_quota_refusal() => {
                self.fail_now(&job, error).await?;
                return Ok(false);
            }
            Err(error) => {
                self.fail(&job, error).await?;
                return Ok(true);
            }
        };
        // SCRX-S1: a folder that already holds a subtitle file is done.
        if has_subtitle(&entries).is_some() {
            self.finish_existing(&job).await?;
            return Ok(true);
        }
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
            Ok(Some(pick)) => self.save_pick(&job, target, &main.name, pick).await,
            Ok(None) => {
                self.none(&job).await?;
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
        target: &str,
        video_name: &str,
        pick: PickedSubtitle,
    ) -> Result<bool, DomainError> {
        let name = pick.file_name(video_name);
        let upload = {
            let write = self.writes.lock().await;
            // SCRX-CR-7: re-list right before the upload — a previous attempt
            // may have settled after this cycle's first listing.
            let entries = match self.cloud.list(&self.session, target).await {
                Ok(entries) => entries,
                Err(error) if error.is_quota_refusal() => {
                    drop(write);
                    self.fail_now(job, error).await?;
                    return Ok(false);
                }
                Err(error) => {
                    drop(write);
                    self.fail(job, error).await?;
                    return Ok(true);
                }
            };
            // SCRX R3: the final name is the upload name; an existing copy is done.
            if entries
                .iter()
                .any(|entry| !entry.folder && entry.name.eq_ignore_ascii_case(&name))
            {
                drop(write);
                self.done(job, Some(&pick.source), Some(&pick.lang)).await?;
                return Ok(true);
            }
            upload_one(
                self.staging.as_ref(),
                self.cloud.as_ref(),
                &self.account,
                &self.session,
                target,
                &name,
                pick.bytes,
            )
            .await
        };
        match upload {
            Ok(_) => {
                self.done(job, Some(&pick.source), Some(&pick.lang)).await?;
                Ok(true)
            }
            // SPC-B01/B03: a quota refusal is not retried by itself and ends
            // the job; the works still pending keep their rows.
            Err(error) if error.is_quota_refusal() => {
                self.fail_now(job, error).await?;
                Ok(false)
            }
            Err(error) => {
                self.fail(job, error).await?;
                Ok(true)
            }
        }
    }

    /// SCRX-S1 / SCRX-CR-6: an existing subtitle finishes the job; keep the
    /// recorded source/lang and only fall back to `existing`.
    async fn finish_existing(&self, job: &SubtitleJob) -> Result<(), DomainError> {
        let source = job.source.as_deref().unwrap_or("existing");
        self.done(job, Some(source), job.lang.as_deref()).await
    }

    async fn done(
        &self,
        job: &SubtitleJob,
        source: Option<&str>,
        lang: Option<&str>,
    ) -> Result<(), DomainError> {
        self.set(
            &job.folder_id,
            SubtitleJobState::Done,
            source,
            lang,
            job.attempts,
            None,
        )
        .await
    }

    async fn none(&self, job: &SubtitleJob) -> Result<(), DomainError> {
        self.set(
            &job.folder_id,
            SubtitleJobState::None,
            None,
            None,
            job.attempts,
            None,
        )
        .await
    }

    /// SPC-B01/B03: mark this job and every waiting one failed at once, in one statement.
    async fn fail_now(&self, job: &SubtitleJob, error: DomainError) -> Result<(), DomainError> {
        let store = Arc::clone(&self.store);
        let account = self.account.clone();
        let folder = job.folder_id.clone();
        let code = crate::transfers::stable_code(error).to_owned();
        let now = store.now_ms();
        let failed = crate::shared::store_call::store_call(move || {
            store.subtitle_fail_quota(&account, &folder, &code, now)
        })
        .await?;
        failed.into_iter().for_each(|job| self.emit(job));
        Ok(())
    }

    async fn fail(&self, job: &SubtitleJob, error: DomainError) -> Result<(), DomainError> {
        let attempts = job.attempts.saturating_add(1);
        let code = crate::transfers::stable_code(error);
        let delay_ms = crate::retry::next_delay_ms(
            &crate::limits::SUBTITLE_RETRY_POLICY,
            attempts.saturating_sub(1),
            None,
        );
        let Some(delay_ms) = delay_ms else {
            return self
                .set(
                    &job.folder_id,
                    SubtitleJobState::Failed,
                    None,
                    None,
                    attempts,
                    Some(code),
                )
                .await;
        };
        // Re-queue at the tail with backoff before its next turn (R2).
        self.set(
            &job.folder_id,
            SubtitleJobState::Pending,
            None,
            None,
            attempts,
            Some(code),
        )
        .await?;
        crate::shared::retry::sleep_ms(delay_ms).await;
        Ok(())
    }

    async fn set(
        &self,
        folder: &str,
        state: SubtitleJobState,
        source: Option<&str>,
        lang: Option<&str>,
        attempts: u32,
        error_code: Option<&str>,
    ) -> Result<(), DomainError> {
        let store = Arc::clone(&self.store);
        let account = self.account.clone();
        let folder = folder.to_owned();
        let folder_for_write = folder.clone();
        let source = source.map(str::to_owned);
        let lang = lang.map(str::to_owned);
        let error_code = error_code.map(str::to_owned);
        let now = store.now_ms();
        crate::shared::store_call::store_call(move || {
            store.subtitle_set(
                &account,
                &folder_for_write,
                &SubtitleJobUpdate {
                    state,
                    source: source.as_deref(),
                    lang: lang.as_deref(),
                    attempts,
                    error_code: error_code.as_deref(),
                },
                now,
            )
        })
        .await?;
        let Some(stored) = self.stored(&folder).await? else {
            return Ok(());
        };
        self.emit(stored);
        Ok(())
    }

    async fn stored(&self, folder: &str) -> Result<Option<SubtitleJob>, DomainError> {
        let store = Arc::clone(&self.store);
        let account = self.account.clone();
        let folders = vec![folder.to_owned()];
        let jobs =
            crate::shared::store_call::store_call(move || store.subtitle_jobs(&account, &folders))
                .await?;
        Ok(jobs.into_iter().next())
    }

    fn emit(&self, job: SubtitleJob) {
        crate::shared::sync::lock(&self.counts).record(job.state);
        let _ = self.events.send(job);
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

    #[test]
    fn retry_policy_subtitle_worker() {
        // Parity with the legacy fail(): 0.5 s then 1 s backoff; attempt 3 fails.
        let policy = &crate::limits::SUBTITLE_RETRY_POLICY;
        assert_eq!(crate::retry::next_delay_ms(policy, 0, None), Some(500));
        assert_eq!(crate::retry::next_delay_ms(policy, 1, None), Some(1_000));
        assert_eq!(crate::retry::next_delay_ms(policy, 2, None), None);
    }
}

#[derive(Default)]
struct SubtitleCounts {
    found: u32,
    none: u32,
    failed: u32,
}
impl SubtitleCounts {
    fn record(&mut self, state: SubtitleJobState) {
        match state {
            SubtitleJobState::Done => self.found += 1,
            SubtitleJobState::None => self.none += 1,
            SubtitleJobState::Failed => self.failed += 1,
            _ => {}
        }
    }
    fn report(self, terminal: &crate::library::terminal::TerminalReports) {
        if self.found + self.none + self.failed > 0 {
            terminal.report(mypikpak_domain::settings::TerminalSource::LibrarySubtitle {
                found: self.found,
                none: self.none,
                failed: self.failed,
            });
        }
    }
}

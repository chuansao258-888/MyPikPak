//! SAI-R6: the end of a run. Only a complete one becomes a file, and its request
//! id, stored before the first try, makes sure that it never becomes two.

use super::super::{RunSnapshot, RunState, StoredRun, srt};
use super::{SubtitleAiService, active::ActiveRun};
use crate::shared::{store_call::store_call, sync::lock};
use mypikpak_domain::{drive::EntryId, error::DomainError};
use std::sync::Arc;

impl SubtitleAiService {
    /// The film is finished. Without lines, or without a place for a file, this
    /// is the end.
    pub(super) async fn finish_run(
        self: &Arc<Self>,
        run: &Arc<ActiveRun>,
    ) -> Result<(), DomainError> {
        if run.duration_ms() == 0 {
            return Err(DomainError::SourceUnreadable);
        }
        if run.is_shared() || run.uploaded().is_some() || run.srt_text().is_none() {
            self.end_run(run, RunState::Done).await;
            return Ok(());
        }
        self.set_state(run, RunState::Uploading);
        self.save(run).await?;
        self.begin_upload(run)
    }

    /// 「重试」: only the upload, from the stored lines.
    pub async fn retry_upload(
        self: &Arc<Self>,
        expected_session_id: &str,
        run_id: &str,
    ) -> Result<RunSnapshot, DomainError> {
        if let Some(active) = lock(&self.state).by_id(run_id) {
            return Ok(active.snapshot());
        }
        let stored = self
            .open_uploads(expected_session_id)
            .await?
            .into_iter()
            .find(|stored| stored.request_id == run_id)
            .ok_or(DomainError::OperationNotFound)?;
        let run = uploading_run(expected_session_id, stored);
        self.begin_upload(&run)?;
        Ok(run.snapshot())
    }

    /// After the sign-in at the start of the app.
    pub async fn resume_open_uploads(
        self: &Arc<Self>,
        expected_session_id: &str,
    ) -> Result<(), DomainError> {
        for stored in self.open_uploads(expected_session_id).await? {
            self.begin_upload(&uploading_run(expected_session_id, stored))?;
        }
        Ok(())
    }

    async fn open_uploads(&self, expected_session_id: &str) -> Result<Vec<StoredRun>, DomainError> {
        let account = self.deps.session.committed_account(expected_session_id)?;
        let runs = Arc::clone(&self.deps.runs);
        store_call(move || runs.list_open_uploads(&account)).await
    }

    fn begin_upload(self: &Arc<Self>, run: &Arc<ActiveRun>) -> Result<(), DomainError> {
        let mut state = lock(&self.state);
        if state
            .by_key(run.key())
            .is_some_and(|active| !Arc::ptr_eq(&active, run))
        {
            // The same film was started again in the meantime; that run uploads.
            return Ok(());
        }
        let tasks = &self.deps.tasks;
        let (service, uploading) = (Arc::clone(self), Arc::clone(run));
        tasks
            .try_spawn(
                "playback.subtitle-ai-upload",
                tasks.account_scope(&run.key().account),
                async move { service.upload(&uploading).await },
            )
            .ok_or(DomainError::SessionChanged)?;
        state.begin_upload(Arc::clone(run));
        self.publish(&state);
        Ok(())
    }

    async fn upload(&self, run: &ActiveRun) {
        let result = tokio::select! {
            biased;
            () = run.stopped() => return,
            result = self.put_file(run) => result,
        };
        let last = match result {
            Ok(file) => {
                run.set_uploaded(file.clone());
                let _ = self.deps.view.note_upload(run.key(), &file).await;
                RunState::Done
            }
            Err(_) => RunState::UploadFailed,
        };
        self.end_run(run, last).await;
    }

    async fn put_file(&self, run: &ActiveRun) -> Result<EntryId, DomainError> {
        let upload = &self.deps.upload;
        let (account, parent) = (&run.key().account, run.parent());
        self.check_account(run)?;
        if let Some(file) = upload.outcome(account, run.run_id()).await? {
            return Ok(file);
        }
        self.check_account(run)?;
        let names = srt::file_names(&run.video_name(), &run.key().target);
        let taken = upload.taken_names(account, parent.as_ref(), &names).await?;
        let name = srt::free_name(names, &taken).ok_or(DomainError::RequestConflict)?;
        // The name is stored before the put, so a restart still knows it.
        run.set_uploaded_name(name.clone());
        self.save(run).await?;
        let text = run.srt_text().ok_or(DomainError::SubtitleUnavailable)?;
        self.check_account(run)?;
        upload
            .put(
                account,
                parent.as_ref(),
                &name,
                text.into_bytes(),
                run.run_id(),
            )
            .await
    }
}

/// A run whose lines are complete; only the upload is left.
fn uploading_run(login_session: &str, stored: StoredRun) -> Arc<ActiveRun> {
    let stored = StoredRun {
        state: RunState::Uploading,
        ..stored
    };
    Arc::new(ActiveRun::new(login_session, stored, 0, false))
}

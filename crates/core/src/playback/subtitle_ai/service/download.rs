//! SAI-R2, SAI-R4: a download can carry the start that the user pressed. The run
//! begins when the parts are ready, also after the player was closed.

use super::super::ports::RunNotice;
use super::{StartOutcome, StartRequest};
use super::{SubtitleAiService, queue::State};
use crate::shared::{
    sync::lock,
    tasks::{TaskHandle, TaskScope},
};
use mypikpak_domain::error::DomainError;
use std::sync::Arc;

pub(super) struct Download {
    /// Tells a cancelled download that ends late from the one after it.
    ticket: Arc<()>,
    handle: TaskHandle<()>,
    start: Option<CarriedStart>,
}

impl Download {
    pub(super) fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }
}

struct CarriedStart {
    account: String,
    login_session: String,
    request: StartRequest,
}

impl SubtitleAiService {
    /// `folder`: a grant of the system dialog. While a download runs, a second
    /// press only changes what starts after it. How far it is stands in
    /// `PartStore::watch`.
    pub fn download_then_start(
        self: &Arc<Self>,
        expected_session_id: &str,
        folder: Option<String>,
        start: Option<StartRequest>,
    ) -> Result<(), DomainError> {
        let account = self.deps.session.committed_account(expected_session_id)?;
        let start = start.map(|request| CarriedStart {
            account,
            login_session: expected_session_id.to_owned(),
            request,
        });
        let mut state = lock(&self.state);
        if let Some(download) = &mut state.download
            && !download.handle.is_finished()
        {
            if start.is_some() {
                download.start = start;
            }
            return Ok(());
        }
        let ticket = Arc::new(());
        let (service, own) = (Arc::clone(self), Arc::clone(&ticket));
        // The parts belong to the computer, not to an account.
        let handle = self.deps.tasks.spawn(
            "playback.subtitle-ai-download",
            TaskScope::Global,
            async move { service.download(folder, own).await },
        );
        state.download = Some(Download {
            ticket,
            handle,
            start,
        });
        Ok(())
    }

    /// The `.part` file stays for the next try, the start is forgotten.
    pub fn cancel_download(&self) {
        if let Some(download) = lock(&self.state).download.take() {
            download.handle.abort();
        }
    }

    pub(super) fn forget_foreign_start(&self, state: &mut State, account: Option<&str>) {
        if let Some(download) = &mut state.download
            && download
                .start
                .as_ref()
                .is_some_and(|start| account != Some(start.account.as_str()))
        {
            download.start = None;
        }
    }

    async fn download(self: Arc<Self>, folder: Option<String>, ticket: Arc<()>) {
        let result = self.deps.parts.download(folder.as_deref()).await;
        let carried = lock(&self.state)
            .download
            .take_if(|download| Arc::ptr_eq(&download.ticket, &ticket))
            .and_then(|download| download.start);
        let (Ok(()), Some(carried)) = (result, carried) else {
            return;
        };
        let video_name = carried.request.video_name.clone();
        let outcome = self.start(&carried.login_session, carried.request).await;
        if !matches!(
            outcome,
            Ok(StartOutcome::Started(_)) | Err(DomainError::SessionChanged)
        ) {
            self.deps
                .listener
                .notice(RunNotice::Failed, "", &video_name);
        }
    }
}

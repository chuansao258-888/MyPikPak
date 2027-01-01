//! SAI-R12: each run notice becomes one workspace feedback message. The video
//! name is never logged.

use std::sync::Arc;

use mypikpak_core::playback::subtitle_ai::ports::{RunListener, RunNotice};

use crate::{ipc::dto::WorkspaceFeedbackKindDto, wiring::playback::WorkspaceFeedbackHub};

/// SAI-R12: sends `RunNotice` values to the signed-in workspace.
pub struct WorkspaceRunListener {
    hub: Arc<WorkspaceFeedbackHub>,
}

impl WorkspaceRunListener {
    pub fn new(hub: Arc<WorkspaceFeedbackHub>) -> Self {
        Self { hub }
    }
}

impl RunListener for WorkspaceRunListener {
    // reuse-ignore: RunListener port method; emit_subtitle_ai is the hub send
    fn notice(&self, notice: RunNotice, run_id: &str, video_name: &str) {
        let kind = match notice {
            RunNotice::GoesOn => WorkspaceFeedbackKindDto::SubtitleAiContinues,
            RunNotice::Done => WorkspaceFeedbackKindDto::SubtitleAiDone,
            RunNotice::Failed => WorkspaceFeedbackKindDto::SubtitleAiFailed,
        };
        self.hub.emit_subtitle_ai(kind, run_id, video_name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sai_r12_a_notice_reaches_the_workspace_with_run_and_name() {
        let hub = Arc::new(WorkspaceFeedbackHub::default());
        let mut rx = hub.subscribe("workspace", "session-a", "account-a", 1);
        let listener = WorkspaceRunListener::new(Arc::clone(&hub));

        listener.notice(RunNotice::GoesOn, "run-1", "film.mp4");

        let event = rx.try_recv().expect("notice");
        assert_eq!(event.kind, WorkspaceFeedbackKindDto::SubtitleAiContinues);
        assert_eq!(event.run_id.as_deref(), Some("run-1"));
        assert_eq!(event.entry_name.as_deref(), Some("film.mp4"));
        assert_eq!(event.expected_session_id, "session-a");
        assert_eq!(event.workspace_window_id, "workspace");

        listener.notice(RunNotice::Done, "run-1", "film.mp4");
        assert_eq!(
            rx.try_recv().expect("done").kind,
            WorkspaceFeedbackKindDto::SubtitleAiDone
        );
        listener.notice(RunNotice::Failed, "run-1", "film.mp4");
        assert_eq!(
            rx.try_recv().expect("failed").kind,
            WorkspaceFeedbackKindDto::SubtitleAiFailed
        );
    }

    #[test]
    fn sai_r12_a_notice_of_an_old_session_goes_nowhere() {
        let hub = Arc::new(WorkspaceFeedbackHub::default());
        let mut old = hub.subscribe("workspace", "session-old", "account-a", 1);
        hub.retain_login_session(Some("session-new"));
        let listener = WorkspaceRunListener::new(Arc::clone(&hub));

        listener.notice(RunNotice::Done, "run-1", "film.mp4");

        assert!(old.try_recv().is_err());

        let mut current = hub.subscribe("workspace", "session-new", "account-a", 2);
        hub.retain_login_session(Some("session-new"));
        listener.notice(RunNotice::GoesOn, "run-2", "other.mp4");
        let event = current.try_recv().expect("current session");
        assert_eq!(event.run_id.as_deref(), Some("run-2"));
        assert_eq!(event.expected_session_id, "session-new");
    }

    #[test]
    fn sai_r12_a_notice_without_a_subscriber_is_no_error() {
        let hub = Arc::new(WorkspaceFeedbackHub::default());
        let listener = WorkspaceRunListener::new(hub);
        listener.notice(RunNotice::Failed, "", "film.mp4");
    }
}

//! Startup and session recovery for the subtitle service.

use super::SubtitleAiRuntime;
use mypikpak_core::tasks::{TaskRegistry, TaskScope};
use std::sync::Arc;

/// Starts only after the window is built or the hidden application is ready.
pub fn start(
    runtime: Arc<SubtitleAiRuntime>,
    tasks: &TaskRegistry,
    ready: tokio::sync::watch::Sender<bool>,
) {
    tasks.spawn("subtitle-ai.startup", TaskScope::Global, async move {
        let _ = runtime.service.start_up().await;
        let _ = runtime.store.detect().await;
        ready.send_replace(true);
    });
}

/// Recovery waits for startup cleanup, without delaying the session watcher.
pub fn resume(
    runtime: Arc<SubtitleAiRuntime>,
    tasks: &TaskRegistry,
    mut ready: tokio::sync::watch::Receiver<bool>,
    session: String,
    account: &str,
) {
    let _ = tasks.try_spawn(
        "subtitle-ai.resume-uploads",
        tasks.account_scope(account),
        async move {
            if ready.wait_for(|ready| *ready).await.is_ok() {
                let _ = runtime.service.resume_open_uploads(&session).await;
            }
        },
    );
}

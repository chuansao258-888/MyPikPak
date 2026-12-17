//! Session view types and cleanup modes.

use std::sync::{Arc, Mutex};

use mypikpak_domain::session::AttemptId;
use tokio::sync::mpsc;

use crate::session::state::{SessionEvent, State};

#[derive(Clone, Copy)]
pub(in crate::session) enum CleanupMode {
    Startup,
    Logout(Option<u32>),
    BeforeSave,
}

#[derive(Default)]
pub struct LogoutInput {
    pub expected_session_id: Option<String>,
    pub attempt_id: Option<AttemptId>,
    pub retry_revision: Option<u32>,
}

pub struct SessionSubscription {
    pub(in crate::session) key: u64,
    pub(in crate::session) state: Arc<Mutex<State>>,
    pub(in crate::session) receiver: mpsc::UnboundedReceiver<SessionEvent>,
}

impl SessionSubscription {
    pub async fn recv(&mut self) -> Option<SessionEvent> {
        self.receiver.recv().await
    }
}

impl Drop for SessionSubscription {
    fn drop(&mut self) {
        crate::shared::sync::lock(&self.state)
            .subscribers
            .remove(&self.key);
    }
}

use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, Mutex},
};

use mypikpak_core::{cloud::CloudService, settings::NotificationPort, transfers::TransferService};
use mypikpak_domain::settings::{
    NotificationKind, NotificationPermission, TerminalEvent, TerminalSource,
};
use tokio::sync::mpsc;

pub use crate::platform::notifications::notification_copy;

pub const MAX_SEEN_TERMINAL_EVENTS: usize = 4096;

#[derive(Default)]
struct SeenRing {
    set: HashSet<(String, u64)>,
    order: VecDeque<(String, u64)>,
}

impl SeenRing {
    fn insert(&mut self, key: (String, u64)) -> bool {
        if self.set.contains(&key) {
            return false;
        }
        if self.order.len() >= MAX_SEEN_TERMINAL_EVENTS
            && let Some(oldest) = self.order.pop_front()
        {
            self.set.remove(&oldest);
        }
        self.set.insert(key.clone());
        self.order.push_back(key);
        true
    }

    fn len(&self) -> usize {
        self.set.len()
    }
}

pub struct NotificationBridge {
    port: Arc<dyn NotificationPort>,
    switches: Mutex<(bool, bool)>,
    seen: Mutex<SeenRing>,
}

impl NotificationBridge {
    pub fn accept_event(event: &TerminalEvent) -> bool {
        !(event.source == TerminalSource::Download && event.kind == NotificationKind::TaskCompleted)
    }
    pub fn new(port: Arc<dyn NotificationPort>) -> Self {
        Self {
            port,
            switches: Mutex::new((true, true)),
            seen: Mutex::new(SeenRing::default()),
        }
    }

    pub fn set_enabled(&self, completed: bool, failed: bool) {
        *self.switches.lock().unwrap() = (completed, failed);
    }

    pub fn seen_len(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    pub fn record_baseline(&self, baseline: &[TerminalEvent]) {
        let mut seen = self.seen.lock().unwrap();
        for event in baseline {
            seen.insert((event.task_id.clone(), event.revision));
        }
    }

    /// Processes a single terminal event: enforces switches, dedupes by
    /// `(task_id, revision)`, and checks permission before calling `deliver`.
    pub async fn handle_event(&self, event: TerminalEvent) -> bool {
        if !Self::accept_event(&event) {
            return false;
        }
        let (completed_on, failed_on) = *self.switches.lock().unwrap();
        let allowed = match event.kind {
            NotificationKind::TaskCompleted => completed_on,
            NotificationKind::TaskFailed => failed_on,
        };
        if !allowed {
            return false;
        }
        if !self
            .seen
            .lock()
            .unwrap()
            .insert((event.task_id, event.revision))
        {
            return false;
        }
        match self.port.permission().await {
            Ok(NotificationPermission::Denied) | Err(_) => return false,
            Ok(NotificationPermission::Granted | NotificationPermission::Unknown) => {}
        }
        self.port.deliver(event.kind).await.is_ok()
    }

    pub fn spawn_stream(
        self: &Arc<Self>,
        tasks: &crate::platform::tasks::TaskRegistry,
        baseline: Vec<TerminalEvent>,
        mut rx: mpsc::UnboundedReceiver<TerminalEvent>,
    ) -> crate::platform::tasks::TaskHandle<()> {
        self.record_baseline(&baseline);
        let bridge = Arc::clone(self);
        tasks.spawn(
            "notifications.stream",
            crate::platform::tasks::TaskScope::Global,
            async move {
                while let Some(event) = rx.recv().await {
                    let _ = bridge.handle_event(event).await;
                }
            },
        )
    }

    pub fn start_observers(
        self: &Arc<Self>,
        tasks: &crate::platform::tasks::TaskRegistry,
        transfer: Arc<TransferService>,
        cloud: Arc<CloudService>,
    ) {
        let (cloud_baseline, cloud_rx) = cloud.observe_terminal();
        self.spawn_stream(tasks, cloud_baseline, cloud_rx);

        let bridge = Arc::clone(self);
        let tasks = tasks.clone();
        tasks.spawn(
            "notifications.transfer_observer",
            crate::platform::tasks::TaskScope::Global,
            async move {
                if let Ok((baseline, mut rx)) = transfer.observe_terminal().await {
                    bridge.record_baseline(&baseline);
                    while let Some(event) = rx.recv().await {
                        let _ = bridge.handle_event(event).await;
                    }
                }
            },
        );
    }

    /// Notification click handler: focuses the workspace window only.
    pub fn focus_workspace<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
        use tauri::Manager;
        if let Some(window) = app.get_webview_window("workspace") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
}

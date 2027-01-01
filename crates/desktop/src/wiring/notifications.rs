use mypikpak_core::sync::lock;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use mypikpak_core::{
    cloud::CloudService, library::LibraryService, settings::NotificationPort,
    transfers::TransferService,
};
use mypikpak_domain::settings::{
    NotificationKind, NotificationPermission, NotificationSummary, NotificationTopic,
    TerminalEvent, TerminalSource,
};
use tokio::sync::mpsc;

pub use crate::platform::notifications::notification_copy;

pub use crate::limits::NOTIFICATION_MAX_SEEN_TERMINAL_EVENTS as MAX_SEEN_TERMINAL_EVENTS;

const TRANSFER_TOPICS: &[NotificationTopic] =
    &[NotificationTopic::Upload, NotificationTopic::Download];
const CLOUD_TOPICS: &[NotificationTopic] = &[NotificationTopic::Cloud];
const LIBRARY_TOPICS: &[NotificationTopic] = &[
    NotificationTopic::LibraryWrite,
    NotificationTopic::LibrarySubtitle,
];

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
    pending: Mutex<HashMap<NotificationTopic, NotificationSummary>>,
    focused: AtomicBool,
    hidden: AtomicBool,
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
            pending: Mutex::new(HashMap::new()),
            focused: AtomicBool::new(false),
            hidden: AtomicBool::new(false),
        }
    }

    pub fn set_enabled(&self, completed: bool, failed: bool) {
        *lock(&self.switches) = (completed, failed);
    }

    pub fn set_hidden(&self, hidden: bool) {
        self.hidden.store(hidden, Ordering::SeqCst);
    }

    fn suppress_delivery(&self) -> bool {
        self.focused.load(Ordering::SeqCst) || self.hidden.load(Ordering::SeqCst)
    }

    pub fn set_focused(&self, focused: bool) {
        self.focused.store(focused, Ordering::SeqCst);
    }

    pub fn seen_len(&self) -> usize {
        lock(&self.seen).len()
    }

    pub fn record_baseline(&self, baseline: &[TerminalEvent]) {
        let mut seen = lock(&self.seen);
        for event in baseline {
            seen.insert((event.task_id.clone(), event.revision));
        }
    }

    /// Accepts one new terminal event and merges it into the pending summary.
    pub fn collect(&self, event: TerminalEvent) -> bool {
        if !Self::accept_event(&event) {
            return false;
        }
        let summary = NotificationSummary::of(&event);
        if !lock(&self.seen).insert((event.task_id, event.revision)) {
            return false;
        }
        if self.suppress_delivery() {
            return false;
        }
        let mut pending = lock(&self.pending);
        pending
            .entry(summary.topic)
            .and_modify(|current| *current = current.merge(summary))
            .or_insert(summary);
        true
    }

    /// Drops or delivers the pending summaries for the given topics.
    pub async fn flush(&self, topics: &[NotificationTopic]) {
        let summaries: Vec<_> = {
            let mut pending = lock(&self.pending);
            topics
                .iter()
                .filter_map(|topic| pending.remove(topic))
                .collect()
        };
        if summaries.is_empty() || self.suppress_delivery() {
            return;
        }
        let (completed_on, failed_on) = *lock(&self.switches);
        let summaries: Vec<_> = summaries
            .into_iter()
            .filter_map(|summary| summary.allowed(completed_on, failed_on))
            .collect();
        if summaries.is_empty() {
            return;
        }
        match self.port.permission().await {
            Ok(NotificationPermission::Denied) | Err(_) => return,
            Ok(NotificationPermission::Granted | NotificationPermission::Unknown) => {}
        }
        if self.suppress_delivery() {
            return;
        }
        for summary in summaries {
            let _ = self.port.deliver(summary).await;
        }
    }

    /// LC-124 R7: announces a finished save (share or cloud add) using the
    /// same focus guard, notification switches, and counts-only copy.
    pub async fn announce(&self, topic: NotificationTopic, done: u32, failed: u32) {
        if !matches!(
            topic,
            NotificationTopic::ShareSave | NotificationTopic::CloudAdd
        ) {
            return;
        }
        if self.suppress_delivery() {
            return;
        }
        let summary = NotificationSummary {
            topic,
            done,
            none: 0,
            failed,
        };
        let (completed_on, failed_on) = *lock(&self.switches);
        let Some(summary) = summary.allowed(completed_on, failed_on) else {
            return;
        };
        match self.port.permission().await {
            Ok(NotificationPermission::Denied) | Err(_) => return,
            Ok(NotificationPermission::Granted | NotificationPermission::Unknown) => {}
        }
        if self.suppress_delivery() {
            return;
        }
        let _ = self.port.deliver(summary).await;
    }

    fn has_pending(&self, topics: &[NotificationTopic]) -> bool {
        let pending = lock(&self.pending);
        topics.iter().any(|topic| pending.contains_key(topic))
    }

    pub async fn run(
        self: Arc<Self>,
        mut rx: mpsc::UnboundedReceiver<TerminalEvent>,
        topics: &'static [NotificationTopic],
        busy: impl Fn() -> bool + Send,
    ) {
        loop {
            let Some(event) = rx.recv().await else {
                self.flush(topics).await;
                return;
            };
            self.collect(event);
            while self.has_pending(topics) {
                match tokio::time::timeout(crate::limits::NOTIFICATION_QUIET, rx.recv()).await {
                    Ok(Some(event)) => {
                        self.collect(event);
                    }
                    Ok(None) => {
                        self.flush(topics).await;
                        return;
                    }
                    Err(_) if !busy() => self.flush(topics).await,
                    Err(_) => {}
                }
            }
        }
    }

    pub fn start_observers(
        self: &Arc<Self>,
        tasks: &mypikpak_core::tasks::TaskRegistry,
        transfer: Arc<TransferService>,
        cloud: Arc<CloudService>,
        library: Option<Arc<LibraryService>>,
    ) {
        let (cloud_baseline, cloud_rx) = cloud.observe_terminal();
        self.record_baseline(&cloud_baseline);
        let bridge = Arc::clone(self);
        tasks.spawn(
            "notifications.cloud_observer",
            mypikpak_core::tasks::TaskScope::Global,
            async move {
                bridge.run(cloud_rx, CLOUD_TOPICS, || false).await;
            },
        );

        if let Some(library) = library {
            let rx = library.observe_terminal();
            let bridge = Arc::clone(self);
            tasks.spawn(
                "notifications.library_observer",
                mypikpak_core::tasks::TaskScope::Global,
                async move {
                    bridge.run(rx, LIBRARY_TOPICS, || false).await;
                },
            );
        }

        let bridge = Arc::clone(self);
        let tasks = tasks.clone();
        tasks.spawn(
            "notifications.transfer_observer",
            mypikpak_core::tasks::TaskScope::Global,
            async move {
                if let Ok((baseline, rx)) = transfer.observe_terminal().await {
                    bridge.record_baseline(&baseline);
                    bridge
                        .run(rx, TRANSFER_TOPICS, move || transfer.busy())
                        .await;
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

#[cfg(test)]
mod cli_tests {
    use super::*;
    use mypikpak_core::settings::SettingsFuture;
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    struct RecordingNotificationPort {
        delivered: AtomicUsize,
    }

    impl NotificationPort for RecordingNotificationPort {
        fn permission(&self) -> SettingsFuture<'_, NotificationPermission> {
            Box::pin(async { Ok(NotificationPermission::Granted) })
        }

        fn deliver(&self, _kind: NotificationSummary) -> SettingsFuture<'_, ()> {
            self.delivered.fetch_add(1, Ordering::Relaxed);
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn cli_r4_a_hidden_app_sends_no_system_notification() {
        let port = Arc::new(RecordingNotificationPort::default());
        let bridge = NotificationBridge::new(port.clone());
        bridge.set_hidden(true);
        assert!(!bridge.collect(TerminalEvent {
            task_id: "task".into(),
            revision: 1,
            source: TerminalSource::Upload,
            kind: NotificationKind::TaskCompleted,
            files_done: 1,
            files_failed: 0,
        }));
        bridge.flush(TRANSFER_TOPICS).await;
        bridge.announce(NotificationTopic::ShareSave, 1, 0).await;
        assert_eq!(port.delivered.load(Ordering::Relaxed), 0);
    }
}

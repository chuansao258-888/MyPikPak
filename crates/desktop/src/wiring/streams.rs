use std::{
    collections::HashMap,
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum StreamKind {
    Login(String),
    Session,
    Transfer,
    Cloud,
    Playback(String),
    WorkspaceFeedback(String),
    DriveChanges,
}

type StreamKey = (String, StreamKind);
type StreamEntry = (u64, crate::platform::tasks::TaskHandle<()>);

pub struct WindowStreams {
    slots: Arc<Mutex<HashMap<StreamKey, StreamEntry>>>,
    generation: AtomicU64,
    tasks: crate::platform::tasks::TaskRegistry,
}

impl Default for WindowStreams {
    fn default() -> Self {
        Self::new(crate::platform::tasks::TaskRegistry::new())
    }
}

impl WindowStreams {
    pub fn new(tasks: crate::platform::tasks::TaskRegistry) -> Self {
        Self {
            slots: Arc::default(),
            generation: AtomicU64::default(),
            tasks,
        }
    }

    pub fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::Relaxed)
    }

    pub fn replace(
        &self,
        label: &str,
        kind: StreamKind,
        generation: u64,
        forward: impl Future<Output = ()> + Send + 'static,
    ) {
        let key = (label.to_owned(), kind);
        let finished_key = key.clone();
        let slots = self.slots.clone();
        let mut registered = self.slots.lock().unwrap();
        if registered.get(&key).is_some_and(|(id, _)| *id > generation) {
            return;
        }
        let handle = self.tasks.spawn(
            "stream.replace",
            crate::platform::tasks::TaskScope::Global,
            async move {
                forward.await;
                let mut slots = slots.lock().unwrap();
                if slots
                    .get(&finished_key)
                    .is_some_and(|(id, _)| *id == generation)
                {
                    slots.remove(&finished_key);
                }
            },
        );
        if let Some((_, old)) = registered.insert(key, (generation, handle)) {
            old.abort();
        }
    }

    /// Stops a window-owned forwarder before its replacement subscribes to an
    /// upstream bounded channel.
    pub fn abort(&self, label: &str, kind: StreamKind) {
        if let Some((_, handle)) = self.slots.lock().unwrap().remove(&(label.to_owned(), kind)) {
            handle.abort();
        }
    }

    pub fn remove_window(&self, label: &str) {
        self.slots
            .lock()
            .unwrap()
            .retain(|(owner, _), (_, handle)| {
                if owner == label {
                    handle.abort();
                    false
                } else {
                    true
                }
            });
    }

    pub fn replace_ready<F, Fut>(
        &self,
        label: &str,
        kind: StreamKind,
        generation: u64,
        forward: F,
    ) -> tokio::sync::oneshot::Receiver<()>
    where
        F: FnOnce(tokio::sync::oneshot::Sender<()>) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let key = (label.to_owned(), kind);
        let finished_key = key.clone();
        let slots = self.slots.clone();
        let (ready, wait) = tokio::sync::oneshot::channel();
        let mut registered = self.slots.lock().unwrap();
        if registered.get(&key).is_some_and(|(id, _)| *id > generation) {
            return wait;
        }
        let handle = self.tasks.spawn(
            "stream.replace_ready",
            crate::platform::tasks::TaskScope::Global,
            async move {
                forward(ready).await;
                let mut slots = slots.lock().unwrap();
                if slots
                    .get(&finished_key)
                    .is_some_and(|(id, _)| *id == generation)
                {
                    slots.remove(&finished_key);
                }
            },
        );
        if let Some((_, old)) = registered.insert(key, (generation, handle)) {
            old.abort();
        }
        wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn brw_b12_resubscribe_replaces_the_previous_window_forwarder() {
        let streams = WindowStreams::default();
        let (dropped, dropped_signal) = tokio::sync::oneshot::channel();
        streams.replace("workspace", StreamKind::DriveChanges, 1, async move {
            struct DropSignal(Option<tokio::sync::oneshot::Sender<()>>);
            impl Drop for DropSignal {
                fn drop(&mut self) {
                    let _ = self.0.take().unwrap().send(());
                }
            }
            let _flag = DropSignal(Some(dropped));
            std::future::pending::<()>().await;
        });
        tokio::task::yield_now().await;
        streams.replace("workspace", StreamKind::DriveChanges, 2, async {});
        // The forwarders run on Tauri's own runtime; observe cancellation
        // directly instead of polling a wall-clock budget under executor load.
        // Either outcome proves the old forwarder was dropped: Ok(()) if it had
        // started (DropSignal fired), Err(RecvError) if it was aborted before its
        // first poll (the captured sender dropped unsent). Only a timeout fails.
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), dropped_signal)
            .await
            .expect("previous window forwarder was not aborted");
        assert!(streams.slots.lock().unwrap().len() <= 1);
    }

    #[tokio::test]
    async fn window_streams_replace_ready_ignores_stale_generation() {
        let streams = WindowStreams::default();
        let ready = streams.replace_ready("workspace", StreamKind::Cloud, 5, |ready| async move {
            let _ = ready.send(());
            std::future::pending::<()>().await;
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), ready)
            .await
            .expect("registered forwarder reported ready")
            .expect("registered forwarder started");

        let stale = streams.replace_ready("workspace", StreamKind::Cloud, 4, |ready| async move {
            let _ = ready.send(());
        });
        let stale_result = tokio::time::timeout(std::time::Duration::from_secs(2), stale)
            .await
            .expect("stale replace resolved");
        assert!(
            stale_result.is_err(),
            "a stale generation must not spawn a replacement"
        );
        assert_eq!(
            streams
                .slots
                .lock()
                .unwrap()
                .get(&("workspace".to_owned(), StreamKind::Cloud))
                .map(|(generation, _)| *generation),
            Some(5),
            "the newer generation must stay registered"
        );
    }
}

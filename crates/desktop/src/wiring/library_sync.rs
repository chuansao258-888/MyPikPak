use mypikpak_core::library::{SyncNotifier, SyncStats};
use mypikpak_domain::error::DomainError;
use std::{
    collections::BTreeSet,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Copy)]
pub(crate) struct LibrarySyncFinished {
    pub outcome: Result<SyncStats, ()>,
}

pub(crate) struct DesktopSyncNotifier {
    sink: OnceLock<SyncFinishedSink>,
}

type SyncFinishedSink = Box<dyn Fn(LibrarySyncFinished, BTreeSet<String>) + Send + Sync>;

impl DesktopSyncNotifier {
    pub(crate) fn new() -> Self {
        Self {
            sink: OnceLock::new(),
        }
    }

    pub(crate) fn bind(
        &self,
        sink: impl Fn(LibrarySyncFinished, BTreeSet<String>) + Send + Sync + 'static,
    ) {
        let _ = self.sink.set(Box::new(sink));
    }
}

fn log_failed(op: &str) {
    crate::platform::diag::log_event(
        crate::platform::diag::LogLevel::Warn,
        "library",
        &crate::platform::diag::DiagEvent {
            op,
            code: "failed",
            elapsed_ms: None,
            fields: &[],
        },
    );
}

impl SyncNotifier for DesktopSyncNotifier {
    fn tags_not_merged(&self) {
        log_failed("library.tags.merge");
    }

    fn finished(
        &self,
        _account: &str,
        requested: &BTreeSet<String>,
        outcome: &Result<SyncStats, DomainError>,
    ) {
        if outcome.is_err() {
            log_failed("library.sync");
        }
        if let Some(sink) = self.sink.get() {
            let outcome = outcome.as_ref().copied().map_err(|_| ());
            sink(LibrarySyncFinished { outcome }, requested.clone());
        }
    }
}

impl Default for DesktopSyncNotifier {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn shared_notifier() -> Arc<DesktopSyncNotifier> {
    Arc::new(DesktopSyncNotifier::new())
}

#[cfg(test)]
mod tests {
    use super::{DesktopSyncNotifier, LibrarySyncFinished};
    use mypikpak_core::library::{SyncNotifier, SyncStats};
    use std::{
        collections::BTreeSet,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    #[test]
    fn library_sync_notifier_unbound_drops_silently() {
        DesktopSyncNotifier::new().finished("account", &BTreeSet::new(), &Ok(SyncStats::default()));
    }

    #[test]
    fn library_changed_event_payload_shape() {
        let notifier = DesktopSyncNotifier::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = calls.clone();
        notifier.bind(move |finished: LibrarySyncFinished, sessions| {
            assert_eq!(sessions, BTreeSet::from(["session".to_owned()]));
            assert_eq!(finished.outcome.unwrap().discovered, 2);
            observed.fetch_add(1, Ordering::SeqCst);
        });
        notifier.finished(
            "account",
            &BTreeSet::from(["session".to_owned()]),
            &Ok(SyncStats {
                discovered: 2,
                added: 1,
                rows_written: 3,
            }),
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn lib_b25_coalesced_sessions_all_notified() {
        let notifier = DesktopSyncNotifier::new();
        let observed = Arc::new(std::sync::Mutex::new(BTreeSet::new()));
        let captured = observed.clone();
        notifier.bind(move |_, sessions| {
            captured.lock().unwrap().extend(sessions);
        });
        notifier.finished(
            "account",
            &BTreeSet::from(["s1".to_owned(), "s2".to_owned()]),
            &Ok(SyncStats::default()),
        );
        assert_eq!(
            *observed.lock().unwrap(),
            BTreeSet::from(["s1".to_owned(), "s2".to_owned()])
        );
    }
}

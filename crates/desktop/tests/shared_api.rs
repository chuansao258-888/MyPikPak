#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::{
    library::{LibraryStore, LibrarySyncQueue, SyncNotifier, SyncStats},
    sync::lock,
    tasks::{TaskRegistry, TaskScope},
};
use mypikpak_domain::error::DomainError;
use mypikpak_storage_sqlite::SqliteTransferStore;
use std::sync::Arc;

#[tokio::test]
async fn core_facade_exposes_task_registry_and_sync_locks() {
    let registry = TaskRegistry::new();
    let handle = registry.spawn("shared-api", TaskScope::Global, async {});
    assert!(handle.await.is_ok());
    let counter = std::sync::Mutex::new(0_i32);
    *lock(&counter) += 1;
    assert_eq!(*lock(&counter), 1);
    registry.shutdown().await;
    assert_eq!(registry.active_count(), 0);
}

struct NoopNotifier;
impl SyncNotifier for NoopNotifier {
    fn finished(
        &self,
        _: &str,
        _: &std::collections::BTreeSet<String>,
        _: &Result<SyncStats, DomainError>,
    ) {
    }
}

#[tokio::test]
async fn library_sync_queue_spawn_failure_is_reported() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Arc::new(
        SqliteTransferStore::open(&dir.path().join("library-sync.sqlite3")).expect("store"),
    ) as Arc<dyn LibraryStore>;
    let tasks = TaskRegistry::new();
    tasks.fail_next_os_spawn_for_test();
    let result = LibrarySyncQueue::with_tasks(store, Arc::new(NoopNotifier), tasks);
    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("failed worker spawn must be reported to the caller"),
    };
    assert!(
        error.to_string().contains("injected"),
        "spawn failure must surface unchanged: {error}"
    );
}

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::{
    sync::lock,
    tasks::{TaskRegistry, TaskScope},
};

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

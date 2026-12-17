//! BE-R4 desktop task registry boundary. Desktop spawn sites use the
//! process-wide `TaskRegistry` through this module; the two serialized helpers
//! remain only for `platform/mpv/controller.rs`, which is owned by a later
//! migration lane.

use std::{
    future::Future,
    sync::{Mutex, OnceLock},
};

pub(crate) use mypikpak_core::tasks::{PollSpec, PollTick, TaskHandle, TaskRegistry, TaskScope};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TaskSite {
    pub name: &'static str,
}

pub(crate) const fn mpv_prewarm_site() -> TaskSite {
    TaskSite {
        name: "mpv.controller.prewarm",
    }
}

pub(crate) const fn mpv_timer_site() -> TaskSite {
    TaskSite {
        name: "mpv.controller.pause_timer",
    }
}

static DESKTOP_TASKS: OnceLock<TaskRegistry> = OnceLock::new();
static ACTIVE_ACCOUNT: Mutex<Option<String>> = Mutex::new(None);

/// The desktop-wide registry bound to Tauri's runtime handle, so spawning is
/// safe from setup, window events, protocol handlers and plain OS threads.
pub(crate) fn registry() -> &'static TaskRegistry {
    DESKTOP_TASKS.get_or_init(|| TaskRegistry::with_runtime(tauri::async_runtime::handle().inner()))
}

pub(crate) fn set_active_account(account: Option<&str>) {
    let mut slot = ACTIVE_ACCOUNT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    *slot = account.map(str::to_owned);
}

pub(crate) fn active_account() -> Option<String> {
    ACTIVE_ACCOUNT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

/// Scope for desktop tasks that belong to the currently active account.
pub(crate) fn active_scope() -> TaskScope {
    active_account()
        .map(TaskScope::account)
        .unwrap_or(TaskScope::Global)
}

/// Spawns onto the stored Tauri runtime handle (`platform/mpv/controller.rs`).
pub(crate) fn spawn_tokio<F>(site: TaskSite, future: F) -> TaskHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    registry().spawn(site.name, TaskScope::Global, future)
}

/// Spawns onto an already-captured runtime handle (`platform/mpv/controller.rs`).
pub(crate) fn spawn_on<F>(
    executor: &tokio::runtime::Handle,
    site: TaskSite,
    future: F,
) -> TaskHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    registry().spawn_on(executor, site.name, TaskScope::Global, future)
}

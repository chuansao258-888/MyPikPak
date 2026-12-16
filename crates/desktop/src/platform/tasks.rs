//! BE-R4 transitional task boundary for the desktop platform/wiring files.
//!
//! Phase 2 (`bef-core`) replaces each helper body with
//! `core::shared::tasks::TaskRegistry` (`spawn`, `spawn_poller`,
//! `cancel_scope`, `shutdown`). Until then every async spawn in our files goes
//! through one of the helpers below and names its site from [`SITES`]; OS
//! thread owners listed in [`SITES`] keep their thread in place until the
//! registry registers their handle.

use std::future::Future;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TaskSite {
    pub name: &'static str,
    /// Original spawn site before this module consolidated it.
    pub original: &'static str,
}

pub(crate) const fn mpv_prewarm_site() -> TaskSite {
    TaskSite {
        name: "mpv.controller.prewarm",
        original: "crates/desktop/src/platform/mpv/controller.rs:205",
    }
}
pub(crate) const fn mpv_timer_site() -> TaskSite {
    TaskSite {
        name: "mpv.controller.pause_timer",
        original: "crates/desktop/src/platform/mpv/controller.rs:272",
    }
}
pub(crate) const fn clip_popup_update_site() -> TaskSite {
    TaskSite {
        name: "clip_popup.update",
        original: "crates/desktop/src/wiring/clip_popup/windows.rs:68",
    }
}
pub(crate) const fn library_import_nfos_site() -> TaskSite {
    TaskSite {
        name: "library.import_nfos",
        original: "crates/desktop/src/wiring/library.rs:207",
    }
}
pub(crate) const fn diag_pump_site() -> TaskSite {
    TaskSite {
        name: "wiring.diag_pump",
        original: "crates/desktop/src/wiring/mod.rs:80",
    }
}
pub(crate) const fn notification_stream_site() -> TaskSite {
    TaskSite {
        name: "notifications.stream",
        original: "crates/desktop/src/wiring/notifications.rs:111",
    }
}
pub(crate) const fn notification_transfer_site() -> TaskSite {
    TaskSite {
        name: "notifications.transfer_observer",
        original: "crates/desktop/src/wiring/notifications.rs:127",
    }
}
pub(crate) const fn playback_reconnect_site() -> TaskSite {
    TaskSite {
        name: "playback.reconnect",
        original: "crates/desktop/src/wiring/playback.rs:280",
    }
}
pub(crate) const fn playback_event_pump_site() -> TaskSite {
    TaskSite {
        name: "playback.event_pump",
        original: "crates/desktop/src/wiring/playback.rs:411",
    }
}
pub(crate) const fn power_wired_site() -> TaskSite {
    TaskSite {
        name: "wiring.power_observer",
        original: "crates/desktop/src/wiring/power.rs:10",
    }
}
pub(crate) const fn setup_settings_site() -> TaskSite {
    TaskSite {
        name: "setup.settings_apply",
        original: "crates/desktop/src/wiring/setup.rs:405",
    }
}
pub(crate) const fn setup_session_restore_site() -> TaskSite {
    TaskSite {
        name: "setup.session_restore",
        original: "crates/desktop/src/wiring/setup.rs:412",
    }
}
pub(crate) const fn setup_commit_watcher_site() -> TaskSite {
    TaskSite {
        name: "setup.commit_watcher",
        original: "crates/desktop/src/wiring/setup.rs:477",
    }
}
pub(crate) const fn setup_prewarm_site() -> TaskSite {
    TaskSite {
        name: "setup.prewarm_timer",
        original: "crates/desktop/src/wiring/setup.rs:545",
    }
}
pub(crate) const fn setup_present_fallback_site() -> TaskSite {
    TaskSite {
        name: "setup.present_fallback",
        original: "crates/desktop/src/wiring/setup.rs:558",
    }
}
pub(crate) const fn streams_replace_site() -> TaskSite {
    TaskSite {
        name: "streams.replace",
        original: "crates/desktop/src/wiring/streams.rs:49",
    }
}
pub(crate) const fn streams_replace_ready_site() -> TaskSite {
    TaskSite {
        name: "streams.replace_ready",
        original: "crates/desktop/src/wiring/streams.rs:105",
    }
}
pub(crate) const fn stream_proxy_accept_site() -> TaskSite {
    TaskSite {
        name: "stream_proxy.accept_loop",
        original: "crates/desktop/src/wiring/stream_proxy.rs:82",
    }
}
pub(crate) const fn stream_proxy_chunk_site() -> TaskSite {
    TaskSite {
        name: "stream_proxy.chunk_fetch",
        original: "crates/desktop/src/wiring/stream_proxy.rs:357",
    }
}
pub(crate) const fn stream_proxy_connection_site() -> TaskSite {
    TaskSite {
        name: "stream_proxy.connection",
        original: "crates/desktop/src/wiring/stream_proxy.rs:480",
    }
}
pub(crate) const fn clipboard_listener_thread_site() -> TaskSite {
    TaskSite {
        name: "clipboard_listener.thread",
        original: "crates/desktop/src/platform/clipboard_listener.rs:42",
    }
}
pub(crate) const fn mpv_event_thread_site() -> TaskSite {
    TaskSite {
        name: "mpv.player.event_thread",
        original: "crates/desktop/src/platform/mpv/player.rs:154",
    }
}
pub(crate) const fn power_thread_site() -> TaskSite {
    TaskSite {
        name: "platform.power.thread",
        original: "crates/desktop/src/platform/power.rs:14",
    }
}
pub(crate) const fn thumbnail_evict_thread_site() -> TaskSite {
    TaskSite {
        name: "thumbnail_cache.evict_thread",
        original: "crates/desktop/src/platform/thumbnail_cache.rs:171",
    }
}

pub(crate) const SITES: &[TaskSite] = &[
    mpv_prewarm_site(),
    mpv_timer_site(),
    clip_popup_update_site(),
    library_import_nfos_site(),
    diag_pump_site(),
    notification_stream_site(),
    notification_transfer_site(),
    playback_reconnect_site(),
    playback_event_pump_site(),
    power_wired_site(),
    setup_settings_site(),
    setup_session_restore_site(),
    setup_commit_watcher_site(),
    setup_prewarm_site(),
    setup_present_fallback_site(),
    streams_replace_site(),
    streams_replace_ready_site(),
    stream_proxy_accept_site(),
    stream_proxy_chunk_site(),
    stream_proxy_connection_site(),
    clipboard_listener_thread_site(),
    mpv_event_thread_site(),
    power_thread_site(),
    thumbnail_evict_thread_site(),
];

fn record(site: TaskSite) {
    debug_assert!(
        SITES
            .iter()
            .any(|known| known.name == site.name && known.original == site.original),
        "unregistered task site: {}",
        site.name
    );
}

/// Spawns onto Tauri's global async runtime (safe from any thread).
pub(crate) fn spawn_tauri<F>(
    site: TaskSite,
    future: F,
) -> tauri::async_runtime::JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    record(site);
    tauri::async_runtime::handle().spawn(future)
}

/// Spawns onto the current Tokio runtime (`tokio::spawn` equivalent).
pub(crate) fn spawn_tokio<F>(site: TaskSite, future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    record(site);
    tokio::runtime::Handle::current().spawn(future)
}

/// Spawns onto an already-captured Tokio runtime handle.
pub(crate) fn spawn_on<F>(
    executor: &tokio::runtime::Handle,
    site: TaskSite,
    future: F,
) -> tokio::task::JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    record(site);
    executor.spawn(future)
}

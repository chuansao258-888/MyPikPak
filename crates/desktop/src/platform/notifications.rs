use mypikpak_core::settings::{NotificationPort, SettingsFuture};
use mypikpak_domain::{
    error::DomainError,
    settings::{NotificationKind, NotificationPermission},
};
use tauri::plugin::PermissionState;
use tauri_plugin_notification::NotificationExt;

/// Static notification copy containing no file name, path, or account.
pub fn notification_copy(kind: NotificationKind) -> (&'static str, &'static str) {
    match kind {
        NotificationKind::TaskCompleted => ("任务已完成", "有传输或云端任务已完成"),
        NotificationKind::TaskFailed => ("任务失败", "有传输或云端任务未完成，请打开应用查看"),
    }
}

/// Desktop notification adapter backed by `tauri-plugin-notification` (Rust-only;
/// no notification capability is granted to the webview).
pub struct TauriNotificationPort<R: tauri::Runtime = tauri::Wry> {
    handle: tauri::AppHandle<R>,
}

impl<R: tauri::Runtime> TauriNotificationPort<R> {
    pub fn new(handle: tauri::AppHandle<R>) -> Self {
        Self { handle }
    }
}

impl<R: tauri::Runtime> NotificationPort for TauriNotificationPort<R> {
    fn permission(&self) -> SettingsFuture<'_, NotificationPermission> {
        Box::pin(async move {
            let mapped = match self.handle.notification().permission_state() {
                Ok(PermissionState::Granted) => NotificationPermission::Granted,
                Ok(PermissionState::Denied) => NotificationPermission::Denied,
                Ok(PermissionState::Prompt | PermissionState::PromptWithRationale) | Err(_) => {
                    NotificationPermission::Unknown
                }
            };
            Ok(mapped)
        })
    }

    fn deliver(&self, kind: NotificationKind) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            let (title, body) = notification_copy(kind);
            self.handle
                .notification()
                .builder()
                .title(title)
                .body(body)
                .show()
                .map_err(|_| DomainError::PermissionDenied)
        })
    }
}

/// Fallback notification port for headless unit/wiring tests without a Tauri `AppHandle`.
#[derive(Default)]
pub struct WindowsNotificationPort;

impl WindowsNotificationPort {
    pub fn new() -> Self {
        Self
    }
}

impl NotificationPort for WindowsNotificationPort {
    fn permission(&self) -> SettingsFuture<'_, NotificationPermission> {
        Box::pin(async { Ok(NotificationPermission::Unknown) })
    }

    fn deliver(&self, _kind: NotificationKind) -> SettingsFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

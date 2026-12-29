use mypikpak_core::settings::{NotificationPort, SettingsFuture};
use mypikpak_domain::{
    error::DomainError,
    settings::{NotificationPermission, NotificationSummary, NotificationTopic},
};
use tauri::plugin::PermissionState;
use tauri_plugin_notification::NotificationExt;

/// Notification copy contains counts but no file names, paths, or accounts.
pub fn notification_copy(summary: &NotificationSummary) -> (String, String) {
    let NotificationSummary {
        topic,
        done,
        none,
        failed,
    } = *summary;
    let (name, unit) = match topic {
        NotificationTopic::Upload => ("上传", "文件"),
        NotificationTopic::Download => ("下载", "文件"),
        NotificationTopic::Cloud => ("云端任务", "任务"),
        NotificationTopic::LibraryWrite => ("刮削", "部"),
        NotificationTopic::LibrarySubtitle => return subtitle_copy(done, none, failed),
        NotificationTopic::ShareSave => return share_save_copy(done, failed),
        NotificationTopic::CloudAdd => return cloud_add_copy(done, failed),
    };
    let title = format!("{name}{}", if failed == 0 { "完成" } else { "结束" });
    let body = if topic == NotificationTopic::LibraryWrite {
        match (done > 0, failed > 0) {
            (true, true) => format!("{done} 部已写入，{failed} 部失败"),
            (true, false) => format!("已写入 {done} 部"),
            _ => format!("{failed} 部失败"),
        }
    } else {
        match (done > 0, failed > 0) {
            (true, true) => format!("{done} 个完成，{failed} 个失败"),
            (true, false) => format!("{done} 个{unit}"),
            _ => format!("{failed} 个失败"),
        }
    };
    (title, body)
}

fn subtitle_copy(done: u32, none: u32, failed: u32) -> (String, String) {
    let mut parts = Vec::new();
    if done > 0 {
        parts.push(format!("已找到 {done} 部"));
    }
    if none > 0 {
        parts.push(format!("{none} 部没有"));
    }
    if failed > 0 {
        parts.push(format!("{failed} 部失败"));
    }
    let body = if done == 0 && failed == 0 && none > 0 {
        "没有找到".to_owned()
    } else if done == 0 && none == 0 && failed > 0 {
        "查找失败".to_owned()
    } else {
        parts.join("，")
    };
    ("字幕".to_owned(), body)
}

fn share_save_copy(done: u32, failed: u32) -> (String, String) {
    if failed == 0 {
        ("转存完成".to_owned(), format!("已保存 {done} 项"))
    } else if done > 0 {
        (
            "转存没有成功".to_owned(),
            format!("{done} 项已保存，{failed} 项失败"),
        )
    } else {
        ("转存没有成功".to_owned(), format!("{failed} 项失败"))
    }
}

fn cloud_add_copy(done: u32, failed: u32) -> (String, String) {
    if failed == 0 {
        ("已加入云下载".to_owned(), format!("{done} 个任务"))
    } else if done > 0 {
        (
            "没有加入云下载".to_owned(),
            format!("{done} 个已加入，{failed} 个失败"),
        )
    } else {
        ("没有加入云下载".to_owned(), format!("{failed} 个失败"))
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

    fn deliver(&self, summary: NotificationSummary) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            let (title, body) = notification_copy(&summary);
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

    fn deliver(&self, _summary: NotificationSummary) -> SettingsFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

use std::path::Path;

use specta_typescript::Typescript;
use tauri::Runtime;
use tauri_specta::{Builder, ErrorHandlingMode, collect_commands};

use super::error::IpcError;

pub fn builder<R: Runtime>() -> Builder<R> {
    Builder::new()
        .commands(collect_commands![
            crate::commands::capability::capability_get::<tauri::Wry>,
            crate::commands::drive::drive_list::<tauri::Wry>,
            crate::commands::drive::drive_get::<tauri::Wry>,
            crate::commands::session::session_get::<tauri::Wry>,
            crate::commands::session::session_start_login::<tauri::Wry>,
            crate::commands::session::session_cancel_login::<tauri::Wry>,
            crate::commands::session::session_logout::<tauri::Wry>,
            crate::commands::session::session_subscribe::<tauri::Wry>,
            crate::commands::transfers::transfer_pick_directory::<tauri::Wry>,
            crate::commands::transfers::transfer_enqueue_download::<tauri::Wry>,
            crate::commands::transfers::transfer_get_snapshot::<tauri::Wry>,
            crate::commands::transfers::transfer_subscribe::<tauri::Wry>,
            crate::commands::transfers::transfer_pause::<tauri::Wry>,
            crate::commands::transfers::transfer_resume::<tauri::Wry>,
            crate::commands::transfers::transfer_retry::<tauri::Wry>,
            crate::commands::transfers::transfer_cancel::<tauri::Wry>,
            crate::commands::transfers::transfer_remove::<tauri::Wry>,
            crate::commands::transfers::transfer_reveal::<tauri::Wry>,
        ])
        .typ::<IpcError>()
        .error_handling(ErrorHandlingMode::Throw)
}

pub fn export(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    builder::<tauri::Wry>().export(Typescript::default(), path)?;
    let content = std::fs::read_to_string(path)?;
    if content.contains("\r\n") {
        std::fs::write(path, content.replace("\r\n", "\n"))?;
    }
    Ok(())
}

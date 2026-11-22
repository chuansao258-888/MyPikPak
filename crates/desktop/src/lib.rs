pub mod commands;
pub mod ipc;
pub mod platform;
pub mod wiring;

use tauri::Manager;

pub fn run() {
    let commands = ipc::export::builder();
    tauri::Builder::default()
        .invoke_handler(commands.invoke_handler())
        .setup(wiring::setup)
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                window
                    .state::<wiring::AppState>()
                    .streams
                    .remove_window(window.label());
            }
        })
        .run(tauri::generate_context!())
        .expect("desktop host startup failed");
}

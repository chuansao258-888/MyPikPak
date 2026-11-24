pub mod commands;
pub mod ipc;
pub mod platform;
pub mod windows;
pub mod wiring;
pub use wiring::power as wiring_power;

use tauri::Manager;

pub fn run() {
    let commands = ipc::export::builder();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            windows::workspace::activate(app);
        }))
        .invoke_handler(commands.invoke_handler())
        .setup(wiring::setup)
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                windows::workspace::on_close_requested(window, api);
            }
            tauri::WindowEvent::Destroyed => {
                window
                    .state::<wiring::AppState>()
                    .streams
                    .remove_window(window.label());
            }
            _ => {}
        })
        .run(tauri::generate_context!())
        .expect("desktop host startup failed");
}

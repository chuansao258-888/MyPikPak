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
            crate::commands::drive::drive_list_facet::<tauri::Wry>,
            crate::commands::drive::drive_get::<tauri::Wry>,
            crate::commands::drive::drive_create_folder::<tauri::Wry>,
            crate::commands::drive::drive_rename::<tauri::Wry>,
            crate::commands::drive::drive_set_starred::<tauri::Wry>,
            crate::commands::drive::drive_list_folders::<tauri::Wry>,
            crate::commands::drive::drive_move::<tauri::Wry>,
            crate::commands::drive::drive_copy::<tauri::Wry>,
            crate::commands::drive::drive_reconcile_mutation::<tauri::Wry>,
            crate::commands::trash::trash_move::<tauri::Wry>,
            crate::commands::trash::trash_list::<tauri::Wry>,
            crate::commands::trash::trash_restore::<tauri::Wry>,
            crate::commands::trash::trash_issue_confirmation::<tauri::Wry>,
            crate::commands::trash::trash_delete_permanently::<tauri::Wry>,
            crate::commands::trash::trash_empty::<tauri::Wry>,
            crate::commands::trash::trash_reconcile_mutation::<tauri::Wry>,
            crate::commands::session::session_get::<tauri::Wry>,
            crate::commands::share::share_create::<tauri::Wry>,
            crate::commands::share::share_copy_link::<tauri::Wry>,
            crate::commands::share::share_list::<tauri::Wry>,
            crate::commands::share::share_get::<tauri::Wry>,
            crate::commands::share::share_update::<tauri::Wry>,
            crate::commands::share::share_issue_revoke_confirmation::<tauri::Wry>,
            crate::commands::share::share_revoke::<tauri::Wry>,
            crate::commands::share::share_reconcile_mutation::<tauri::Wry>,
            crate::commands::share::share_resolve_code::<tauri::Wry>,
            crate::commands::share::share_save::<tauri::Wry>,
            crate::commands::session::session_start_login::<tauri::Wry>,
            crate::commands::session::session_cancel_login::<tauri::Wry>,
            crate::commands::session::session_logout::<tauri::Wry>,
            crate::commands::session::session_subscribe::<tauri::Wry>,
            crate::commands::transfers::transfer_pick_directory::<tauri::Wry>,
            crate::commands::transfers::transfer_enqueue_download::<tauri::Wry>,
            crate::commands::transfers::transfer_pick_upload_sources::<tauri::Wry>,
            crate::commands::transfers::transfer_enqueue_upload::<tauri::Wry>,
            crate::commands::transfers::transfer_reconcile_upload::<tauri::Wry>,
            crate::commands::transfers::transfer_get_snapshot::<tauri::Wry>,
            crate::commands::transfers::transfer_subscribe::<tauri::Wry>,
            crate::commands::transfers::transfer_pause::<tauri::Wry>,
            crate::commands::transfers::transfer_resume::<tauri::Wry>,
            crate::commands::transfers::transfer_retry::<tauri::Wry>,
            crate::commands::transfers::transfer_cancel::<tauri::Wry>,
            crate::commands::transfers::transfer_remove::<tauri::Wry>,
            crate::commands::transfers::transfer_reveal::<tauri::Wry>,
            crate::commands::cloud::cloud_pick_torrent::<tauri::Wry>,
            crate::commands::cloud::cloud_read_clipboard_magnet::<tauri::Wry>,
            crate::commands::cloud::cloud_precheck_links::<tauri::Wry>,
            crate::commands::cloud::cloud_create_tasks::<tauri::Wry>,
            crate::commands::cloud::cloud_create_tar_pack::<tauri::Wry>,
            crate::commands::cloud::cloud_get_tar_status::<tauri::Wry>,
            crate::commands::cloud::cloud_reconcile_submission::<tauri::Wry>,
            crate::commands::cloud::cloud_list_tasks::<tauri::Wry>,
            crate::commands::cloud::cloud_subscribe::<tauri::Wry>,
            crate::commands::cloud::cloud_set_polling::<tauri::Wry>,
            crate::commands::cloud::cloud_remove_task::<tauri::Wry>,
            crate::commands::archive::archive_list_entries::<tauri::Wry>,
            crate::commands::archive::archive_issue_operation_id::<tauri::Wry>,
            crate::commands::archive::archive_start_extract::<tauri::Wry>,
            crate::commands::archive::archive_get_status::<tauri::Wry>,
            crate::commands::search::search_query::<tauri::Wry>,
            crate::commands::search::search_history_list::<tauri::Wry>,
            crate::commands::search::search_history_remove::<tauri::Wry>,
            crate::commands::search::search_history_clear::<tauri::Wry>,
            crate::commands::search::search_index_status::<tauri::Wry>,
            crate::commands::search::search_rebuild::<tauri::Wry>,
            crate::commands::search::search_cancel_rebuild::<tauri::Wry>,
            crate::commands::settings::settings_get::<tauri::Wry>,
            crate::commands::settings::settings_update::<tauri::Wry>,
            crate::commands::settings::settings_pick_wallpaper::<tauri::Wry>,
            crate::commands::settings::settings_test_proxy::<tauri::Wry>,
            crate::commands::settings::settings_clear_cache::<tauri::Wry>,
            crate::commands::settings::desktop_check_update::<tauri::Wry>,
            crate::commands::account::account_get_security_summary::<tauri::Wry>,
            crate::commands::window::window_ack_close_request::<tauri::Wry>,
            crate::commands::window::window_confirm_close::<tauri::Wry>,
            crate::commands::window::window_cancel_close::<tauri::Wry>,
            crate::commands::playback::playback_open::<tauri::Wry>,
            crate::commands::playback::playback_bootstrap::<tauri::Wry>,
            crate::commands::playback::playback_control::<tauri::Wry>,
            crate::commands::playback::playback_read_image::<tauri::Wry>,
            crate::commands::playback::playback_read_thumbnail::<tauri::Wry>,
            crate::commands::playback::playback_release_media::<tauri::Wry>,
            crate::commands::playback::playback_fit_window::<tauri::Wry>,
            crate::commands::playback::playback_request_host_action::<tauri::Wry>,
            crate::commands::playback::media_open_default_app::<tauri::Wry>,
            crate::commands::playback::playback_close::<tauri::Wry>,
            crate::commands::playback::playback_close_window::<tauri::Wry>,
            crate::commands::playback::playback_event::<tauri::Wry>,
            crate::commands::player::playback_seek::<tauri::Wry>,
            crate::commands::player::playback_set_rate::<tauri::Wry>,
            crate::commands::player::playback_set_volume::<tauri::Wry>,
            crate::commands::player::playback_switch_variant::<tauri::Wry>,
            crate::commands::player::playback_select_track::<tauri::Wry>,
            crate::commands::player::playback_pick_subtitle::<tauri::Wry>,
            crate::commands::player::playback_refresh_stream::<tauri::Wry>,
            crate::commands::player::playback_list_external_players::<tauri::Wry>,
            crate::commands::player::playback_launch_external::<tauri::Wry>,
            crate::commands::player::playback_set_fullscreen::<tauri::Wry>,
            crate::commands::playback::workspace_feedback::<tauri::Wry>,
            crate::commands::play_history::play_history_list::<tauri::Wry>,
            crate::commands::play_history::play_history_issue_clear_token::<tauri::Wry>,
            crate::commands::play_history::play_history_clear::<tauri::Wry>,
        ])
        .typ::<IpcError>()
        .typ::<crate::ipc::dto::CloseRequestedEventDto>()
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

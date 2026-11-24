fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "capability_get",
            "drive_list",
            "drive_get",
            "drive_create_folder",
            "drive_rename",
            "drive_set_starred",
            "drive_list_folders",
            "drive_move",
            "drive_copy",
            "drive_reconcile_mutation",
            "trash_move",
            "trash_list",
            "trash_restore",
            "trash_issue_confirmation",
            "trash_delete_permanently",
            "trash_empty",
            "trash_reconcile_mutation",
            "session_get",
            "share_create",
            "share_copy_link",
            "share_list",
            "share_get",
            "share_update",
            "share_issue_revoke_confirmation",
            "share_revoke",
            "share_reconcile_mutation",
            "share_resolve_code",
            "share_save",
            "session_start_login",
            "session_cancel_login",
            "session_logout",
            "session_subscribe",
            "transfer_pick_directory",
            "transfer_enqueue_download",
            "transfer_pick_upload_sources",
            "transfer_enqueue_upload",
            "transfer_reconcile_upload",
            "transfer_get_snapshot",
            "transfer_subscribe",
            "transfer_pause",
            "transfer_resume",
            "transfer_retry",
            "transfer_cancel",
            "transfer_remove",
            "transfer_reveal",
            "cloud_pick_torrent",
            "cloud_read_clipboard_magnet",
            "cloud_precheck_links",
            "cloud_create_tasks",
            "cloud_create_tar_pack",
            "cloud_get_tar_status",
            "cloud_reconcile_submission",
            "cloud_list_tasks",
            "cloud_subscribe",
            "cloud_set_polling",
            "cloud_remove_task",
            "archive_list_entries",
            "archive_issue_operation_id",
            "archive_start_extract",
            "archive_get_status",
        ]),
    ))
    .expect("build desktop resources and command permissions");

    // Integration test binaries do not inherit the application's Common Controls manifest.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-tests=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-tests=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    }
}

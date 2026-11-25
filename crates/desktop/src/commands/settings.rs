use std::time::Instant;

use mypikpak_domain::settings::{
    PreferenceKey, SettingsApplyStatus, UpdateCheckResult, WallpaperSelection,
};
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        access,
        dto::{
            ClearCacheResultDto, PickWallpaperResultDto, ProxyTestResultDto,
            SettingsSessionInputDto, SettingsSnapshotDto, SettingsTestProxyInputDto,
            SettingsUpdateInputDto,
        },
        error::IpcError,
    },
    wiring::AppState,
};

const SETTINGS_GET_OPERATION: &str = "settings_get";
const SETTINGS_UPDATE_OPERATION: &str = "settings_update";
const PICK_WALLPAPER_OPERATION: &str = "settings_pick_wallpaper";
const TEST_PROXY_OPERATION: &str = "settings_test_proxy";
const CLEAR_CACHE_OPERATION: &str = "settings_clear_cache";
const CHECK_UPDATE_OPERATION: &str = "desktop_check_update";

#[tauri::command]
#[specta::specta]
pub async fn settings_get<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsSessionInputDto,
) -> Result<SettingsSnapshotDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .settings
        .get(&input.expected_session_id)
        .await
        .map(SettingsSnapshotDto::from)
        .map_err(IpcError::from);
    state.diag_report(SETTINGS_GET_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn settings_update<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsUpdateInputDto,
) -> Result<SettingsApplyStatus, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let committed_wallpaper_token = match (&input.key, &input.value) {
        (
            PreferenceKey::AppearanceWallpaper,
            crate::ipc::dto::PreferenceValueInputDto::Wallpaper(WallpaperSelection::Custom {
                token,
                ..
            }),
        ) => Some(token.clone()),
        _ => None,
    };
    let result = state
        .settings
        .update(&input.expected_session_id, input.key, input.value.into())
        .await
        .map_err(IpcError::from);
    if matches!(result, Ok(SettingsApplyStatus::Applied))
        && let Some(token) = committed_wallpaper_token
    {
        state.mark_wallpaper_committed(&token);
    }
    state.diag_report(SETTINGS_UPDATE_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn settings_pick_wallpaper<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsSessionInputDto,
) -> Result<PickWallpaperResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .settings
        .pick_wallpaper(&input.expected_session_id)
        .await
        .map(|picked| match picked {
            None => PickWallpaperResultDto {
                cancelled: true,
                token: None,
                display_name: None,
                preview_url: None,
            },
            Some(picked) => {
                let preview_url = crate::wiring::wallpaper_preview_url(&picked.token);
                PickWallpaperResultDto {
                    cancelled: false,
                    token: Some(picked.token),
                    display_name: Some(picked.display_name),
                    preview_url: Some(preview_url),
                }
            }
        })
        .map_err(IpcError::from);
    state.diag_report(PICK_WALLPAPER_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn settings_test_proxy<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsTestProxyInputDto,
) -> Result<ProxyTestResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .settings
        .test_proxy(&input.expected_session_id, input.proxy.into())
        .await
        .map(ProxyTestResultDto::from)
        .map_err(IpcError::from);
    state.diag_report(TEST_PROXY_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn settings_clear_cache<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsSessionInputDto,
) -> Result<ClearCacheResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .settings
        .clear_cache(&input.expected_session_id)
        .await
        .map(ClearCacheResultDto::from)
        .map_err(IpcError::from);
    state.diag_report(CLEAR_CACHE_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn desktop_check_update<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsSessionInputDto,
) -> Result<UpdateCheckResult, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .settings
        .check_update(&input.expected_session_id)
        .await
        .map_err(|error| {
            let mut mapped = IpcError::from(error);
            mapped.operation_id = Some(CHECK_UPDATE_OPERATION.into());
            mapped
        });
    state.diag_report(CHECK_UPDATE_OPERATION, started, &result);
    result
}

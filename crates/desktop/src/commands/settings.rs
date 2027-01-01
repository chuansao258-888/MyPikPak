use mypikpak_core::settings::PickedWallpaper;
use mypikpak_domain::settings::{
    PreferenceKey, SettingsApplyStatus, UpdateCheckResult, WallpaperSelection,
};
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, timed_command},
        dto::{
            ClearCacheResultDto, PickWallpaperResultDto, ProxyTestResultDto,
            SettingsSessionInputDto, SettingsSnapshotDto, SettingsTestProxyInputDto,
            SettingsUpdateInputDto, SettingsWallpaperFromEntryInputDto,
        },
        error::IpcError,
    },
    limits::MAX_WALLPAPER_BYTES,
    wiring::AppState,
};

const SETTINGS_GET_OPERATION: &str = "settings_get";
const SETTINGS_UPDATE_OPERATION: &str = "settings_update";
const PICK_WALLPAPER_OPERATION: &str = "settings_pick_wallpaper";
const WALLPAPER_FROM_ENTRY_OPERATION: &str = "settings_wallpaper_from_entry";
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
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, SETTINGS_GET_OPERATION, IpcError::from, async {
        state
            .settings
            .get(&input.expected_session_id)
            .await
            .map(SettingsSnapshotDto::from)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn settings_update<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsUpdateInputDto,
) -> Result<SettingsApplyStatus, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, SETTINGS_UPDATE_OPERATION, IpcError::from, async {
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
        let is_cli_switch = input.key == PreferenceKey::CliEnabled;
        let result = state
            .settings
            .update(&input.expected_session_id, input.key, input.value.into())
            .await;
        if is_cli_switch && matches!(result, Ok(SettingsApplyStatus::Applied)) {
            let enabled = state.settings.cli_enabled().await.unwrap_or(false);
            crate::wiring::control::set_allowed(enabled);
        }
        if matches!(result, Ok(SettingsApplyStatus::Applied))
            && let Some(token) = committed_wallpaper_token
        {
            state.mark_wallpaper_committed(&token);
        }
        result
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn settings_pick_wallpaper<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsSessionInputDto,
) -> Result<PickWallpaperResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, PICK_WALLPAPER_OPERATION, IpcError::from, async {
        state
            .settings
            .pick_wallpaper(&input.expected_session_id)
            .await
            .map(wallpaper_result)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn settings_wallpaper_from_entry<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsWallpaperFromEntryInputDto,
) -> Result<PickWallpaperResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        WALLPAPER_FROM_ENTRY_OPERATION,
        IpcError::from,
        async {
            state
                .settings
                .wallpaper_from_entry(
                    &input.expected_session_id,
                    &input.entry_id,
                    MAX_WALLPAPER_BYTES as usize,
                )
                .await
                .map(|picked| wallpaper_result(Some(picked)))
        },
    )
    .await
}

fn wallpaper_result(picked: Option<PickedWallpaper>) -> PickWallpaperResultDto {
    match picked {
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
    }
}

#[tauri::command]
#[specta::specta]
pub async fn settings_test_proxy<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsTestProxyInputDto,
) -> Result<ProxyTestResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, TEST_PROXY_OPERATION, IpcError::from, async {
        state
            .settings
            .test_proxy(&input.expected_session_id, input.proxy.into())
            .await
            .map(ProxyTestResultDto::from)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn settings_clear_cache<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsSessionInputDto,
) -> Result<ClearCacheResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, CLEAR_CACHE_OPERATION, IpcError::from, async {
        state
            .settings
            .clear_cache(&input.expected_session_id)
            .await
            .map(ClearCacheResultDto::from)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn desktop_check_update<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SettingsSessionInputDto,
) -> Result<UpdateCheckResult, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        CHECK_UPDATE_OPERATION,
        |error| {
            let mut mapped = IpcError::from(error);
            mapped.operation_id = Some(CHECK_UPDATE_OPERATION.into());
            mapped
        },
        async {
            state
                .settings
                .check_update(&input.expected_session_id)
                .await
        },
    )
    .await
}

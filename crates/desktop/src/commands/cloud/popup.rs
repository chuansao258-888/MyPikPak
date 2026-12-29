use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Emitter, Manager, Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope},
        dto::{ClipPopupShareDto, ClipboardMagnetHitDto, cloud::ClipboardLinkKindDto},
        error::IpcError,
    },
    wiring::{AppState, clip_popup::ClipPopupPayload},
};

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipPopupItemDto {
    pub kind: ClipboardLinkKindDto,
    pub grant_id: String,
    pub fingerprint: String,
    pub display_name: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipPopupPayloadDto {
    pub session_id: String,
    pub summary: bool,
    pub items: Vec<ClipPopupItemDto>,
    pub share: Option<ClipPopupShareDto>,
}

impl From<ClipPopupPayload> for ClipPopupPayloadDto {
    fn from(payload: ClipPopupPayload) -> Self {
        Self {
            session_id: payload.session_id,
            summary: payload.summary,
            items: payload
                .items
                .into_iter()
                .map(|item| ClipPopupItemDto {
                    kind: item.kind.into(),
                    grant_id: item.grant_id,
                    fingerprint: item.fingerprint,
                    display_name: item.display_name,
                })
                .collect(),
            share: payload.share.map(ClipPopupShareDto::from),
        }
    }
}

/// CLD-POP-3/4: the popup reads its own hit data. The DTO carries only the
/// kind, grant id, fingerprint and display name — never the raw link.
#[tauri::command]
#[specta::specta]
pub fn clip_popup_payload<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Result<ClipPopupPayloadDto, IpcError> {
    require_scope(&window, WindowScope::ClipPopup)?;
    state
        .clip_popup_payload(window.label())
        .map(ClipPopupPayloadDto::from)
        .ok_or_else(|| mypikpak_domain::error::DomainError::InvalidInput.into())
}

/// R-CLD2「在主窗口查看」: only this explicit action raises the main window. The
/// summary's grants are re-issued bound to the workspace so its create dialog
/// can prefill them; the popup itself never wakes the main window.
#[tauri::command]
#[specta::specta]
pub fn clip_popup_open_main<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    app: AppHandle<R>,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::ClipPopup)?;
    let payload = state
        .clip_popup_payload(window.label())
        .ok_or(mypikpak_domain::error::DomainError::InvalidInput)?;
    let hits: Vec<ClipboardMagnetHitDto> = state
        .reissue_clip_popup_for_workspace(window.label(), &payload.session_id)
        .into_iter()
        .map(ClipboardMagnetHitDto::from)
        .collect();
    if let Some(workspace) = app.get_webview_window("workspace") {
        let _ = workspace.unminimize();
        let _ = workspace.show();
        let _ = workspace.set_focus();
    }
    let _ = app.emit_to("workspace", "clipboard://open-create", &hits);
    Ok(())
}

#[derive(serde::Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipPopupOpenFolderInputDto {
    #[serde(deserialize_with = "crate::ipc::dto::common::required_nullable")]
    #[specta(type = Option<String>)]
    pub folder_id: Option<String>,
    pub folder_name: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipPopupOpenFolderEventDto {
    pub folder_id: Option<String>,
    pub folder_name: String,
}

/// LC-115: raises the main window and asks it to open the folder where a
/// share was saved (`clipboard://open-folder`).
#[tauri::command]
#[specta::specta]
pub fn clip_popup_open_folder<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    app: AppHandle<R>,
    input: ClipPopupOpenFolderInputDto,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::ClipPopup)?;
    state
        .clip_popup_payload(window.label())
        .ok_or(mypikpak_domain::error::DomainError::InvalidInput)?;
    if let Some(workspace) = app.get_webview_window("workspace") {
        let _ = workspace.unminimize();
        let _ = workspace.show();
        let _ = workspace.set_focus();
    }
    let event = ClipPopupOpenFolderEventDto {
        folder_id: input.folder_id,
        folder_name: input.folder_name,
    };
    let _ = app.emit_to("workspace", "clipboard://open-folder", &event);
    Ok(())
}

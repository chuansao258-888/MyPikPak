use mypikpak_domain::{error::DomainError, settings::NotificationTopic};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use tauri::{AppHandle, Emitter, Manager, Runtime, State, WebviewWindow};

use crate::{
    commands::cloud::require_session,
    ipc::{
        command::{WindowScope, require_scope, timed_command},
        dto::{
            ClipPopupShareDto, ClipboardMagnetHitDto, cloud::ClipboardLinkKindDto,
            common::required_nullable,
        },
        error::IpcError,
    },
    wiring::{
        AppState,
        clip_popup::{ClipPopupPayload, ClipPopupSaveOrder},
    },
};

const CLIP_POPUP_HAND_OVER_OPERATION: &str = "clip_popup.hand_over";
const CLIP_POPUP_TAKE_ORDERS_OPERATION: &str = "clip_popup.take_orders";
const SAVE_ANNOUNCE_OPERATION: &str = "notifications.save_announce";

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

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipPopupHandOverInputDto {
    pub expected_session_id: String,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub target_folder_id: Option<String>,
    pub target_folder_name: String,
    #[serde(default)]
    pub passcode: Option<String>,
    #[serde(default)]
    pub stay_in_shared: bool,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub item_count: Option<u32>,
    #[serde(default)]
    #[specta(type = Option<Number>)]
    pub size_bytes: Option<u64>,
    #[serde(default)]
    pub grant_ids: Option<Vec<String>>,
}

/// LC-124 R6: handed from popup to workspace through `clip_popup_take_save_orders`.
/// Deliberately without `Debug` so neither passcodes nor grant tokens are logged.
#[derive(Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClipPopupSaveOrderDto {
    #[serde(rename_all = "camelCase")]
    Links {
        session_id: String,
        items: Vec<ClipboardMagnetHitDto>,
        target_folder_id: Option<String>,
        target_folder_name: String,
    },
    #[serde(rename_all = "camelCase")]
    Share {
        session_id: String,
        share: ClipPopupShareDto,
        title: Option<String>,
        item_count: Option<u32>,
        #[specta(type = Option<Number>)]
        size_bytes: Option<u64>,
        passcode: Option<String>,
        target_folder_id: Option<String>,
        target_folder_name: String,
        stay_in_shared: bool,
    },
}

impl From<ClipPopupSaveOrder> for ClipPopupSaveOrderDto {
    fn from(order: ClipPopupSaveOrder) -> Self {
        match order {
            ClipPopupSaveOrder::Links {
                session_id,
                hits,
                target_folder_id,
                target_folder_name,
            } => Self::Links {
                session_id,
                items: hits.into_iter().map(ClipboardMagnetHitDto::from).collect(),
                target_folder_id,
                target_folder_name,
            },
            ClipPopupSaveOrder::Share {
                session_id,
                share,
                title,
                item_count,
                size_bytes,
                passcode,
                target_folder_id,
                target_folder_name,
                stay_in_shared,
            } => Self::Share {
                session_id,
                share: ClipPopupShareDto::from(share),
                title,
                item_count,
                size_bytes,
                passcode,
                target_folder_id,
                target_folder_name,
                stay_in_shared,
            },
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipPopupTakeOrdersInputDto {
    pub expected_session_id: String,
}

#[derive(Deserialize, Type, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum SaveAnnounceTopicDto {
    ShareSave,
    CloudAdd,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveAnnounceInputDto {
    pub topic: SaveAnnounceTopicDto,
    pub done: u32,
    pub failed: u32,
}

/// LC-124 R6: hands the popup's save order over to the workspace window without
/// raising it. Grants are reissued for `workspace`, queued in FIFO order until
/// taken, and `clipboard://save-order` notifies the workspace.
#[tauri::command]
#[specta::specta]
// reuse-ignore: the command that puts a ClipPopupSaveOrder into the queue, not a second order type.
pub async fn clip_popup_hand_over<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    app: AppHandle<R>,
    input: ClipPopupHandOverInputDto,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::ClipPopup)?;
    timed_command(
        &state,
        CLIP_POPUP_HAND_OVER_OPERATION,
        |error| IpcError::cloud(error, CLIP_POPUP_HAND_OVER_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            if app.get_webview_window("workspace").is_none() {
                return Err(DomainError::InvalidInput);
            }
            let payload = state
                .clip_popup_payload(window.label())
                .ok_or(DomainError::InvalidInput)?;
            if payload.session_id != input.expected_session_id {
                return Err(DomainError::StaleSession);
            }
            let order = if let Some(share) = payload.share {
                let reissued = state.reissue_clip_share_for_workspace(
                    window.label(),
                    &payload.session_id,
                    &share.grant_id,
                    input.passcode,
                )?;
                ClipPopupSaveOrder::Share {
                    session_id: payload.session_id,
                    share: reissued,
                    title: input.title,
                    item_count: input.item_count,
                    size_bytes: input.size_bytes,
                    passcode: None,
                    target_folder_id: input.target_folder_id,
                    target_folder_name: input.target_folder_name,
                    stay_in_shared: input.stay_in_shared,
                }
            } else {
                let all_hits =
                    state.reissue_clip_popup_for_workspace(window.label(), &payload.session_id);
                let hits = match input.grant_ids {
                    Some(ids) => {
                        let allowed: std::collections::HashSet<&str> =
                            payload.items.iter().map(|i| i.grant_id.as_str()).collect();
                        let wanted: std::collections::HashSet<&str> =
                            ids.iter().map(String::as_str).collect();
                        let kept_fps: std::collections::HashSet<&str> = payload
                            .items
                            .iter()
                            .filter(|i| {
                                allowed.contains(i.grant_id.as_str())
                                    && wanted.contains(i.grant_id.as_str())
                            })
                            .map(|i| i.fingerprint.as_str())
                            .collect();
                        all_hits
                            .into_iter()
                            .filter(|h| kept_fps.contains(h.fingerprint.as_str()))
                            .collect()
                    }
                    None => all_hits,
                };
                if hits.is_empty() {
                    return Err(DomainError::InvalidInput);
                }
                ClipPopupSaveOrder::Links {
                    session_id: payload.session_id,
                    hits,
                    target_folder_id: input.target_folder_id,
                    target_folder_name: input.target_folder_name,
                }
            };
            state.push_clip_popup_save_order(order)?;
            let _ = app.emit_to("workspace", "clipboard://save-order", ());
            Ok(())
        },
    )
    .await
}

/// LC-124 R6: drains queued popup save orders for `expected_session_id` in FIFO order.
#[tauri::command]
#[specta::specta]
// reuse-ignore: the command shell around take_clip_popup_save_orders.
pub async fn clip_popup_take_save_orders<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ClipPopupTakeOrdersInputDto,
) -> Result<Vec<ClipPopupSaveOrderDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        CLIP_POPUP_TAKE_ORDERS_OPERATION,
        |error| IpcError::cloud(error, CLIP_POPUP_TAKE_ORDERS_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            Ok(state
                .take_clip_popup_save_orders(&input.expected_session_id)
                .into_iter()
                .map(ClipPopupSaveOrderDto::from)
                .collect())
        },
    )
    .await
}

/// LC-124 R7: announces one finished save through `NotificationBridge`.
#[tauri::command]
#[specta::specta]
// reuse-ignore: the command shell around NotificationBridge::announce.
pub async fn save_announce<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SaveAnnounceInputDto,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        SAVE_ANNOUNCE_OPERATION,
        |error: DomainError| IpcError::cloud(error, SAVE_ANNOUNCE_OPERATION),
        async {
            let topic = match input.topic {
                SaveAnnounceTopicDto::ShareSave => NotificationTopic::ShareSave,
                SaveAnnounceTopicDto::CloudAdd => NotificationTopic::CloudAdd,
            };
            state
                .notifications
                .announce(topic, input.done, input.failed)
                .await;
            Ok(())
        },
    )
    .await
}

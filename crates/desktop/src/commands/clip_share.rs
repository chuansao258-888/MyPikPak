//! LC-115: clipboard share card commands (`clip_share_open`, `clip_share_save`,
//! `clip_share_view`). Accepted from `workspace` and `clip-popup-*`; the share
//! code and passcode stay inside `ClipShareGrants` until `clip_share_view`
//! hands them to the workspace window.

use mypikpak_core::share::{SHARE_RESOLVE_OPERATION, SHARE_SAVE_OPERATION};
use mypikpak_domain::{
    error::DomainError,
    share::{ExternalUnavailableReason, ResolveOutcome},
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use tauri::{AppHandle, Emitter, Manager, Runtime, State, WebviewWindow};

use crate::{
    commands::{cloud::require_session, share::save_share},
    ipc::{
        command::{WindowScope, require_scope, timed_command},
        dto::{ShareSavedDto, common::required_nullable, common::safe_integer},
        error::IpcError,
    },
    wiring::AppState,
};

const CLIP_SHARE_VIEW_OPERATION: &str = "clip_share.view";

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipShareOpenInputDto {
    pub grant_id: String,
    #[serde(default)]
    pub passcode: Option<String>,
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ClipShareOpenDto {
    #[serde(rename_all = "camelCase")]
    Ok {
        title: Option<String>,
        item_count: u32,
        #[specta(type = Option<Number>)]
        size_bytes: Option<u64>,
    },
    PasscodeRequired,
    Unavailable {
        reason: ExternalUnavailableReason,
    },
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipShareSaveInputDto {
    pub grant_id: String,
    #[serde(default)]
    pub passcode: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub target_folder_id: Option<String>,
    #[serde(default)]
    pub stay_in_shared: bool,
    pub request_id: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipShareViewInputDto {
    pub grant_id: String,
    pub expected_session_id: String,
}

/// Emitted ONLY to `workspace` by `clip_share_view`. Deliberately without
/// `Debug` so neither the share code nor the passcode can be formatted to logs.
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipShareOpenEventDto {
    pub share_code: String,
    pub passcode: Option<String>,
}

fn summary_size_bytes(
    items: &[mypikpak_domain::share::SharedFileItem],
) -> Result<Option<u64>, DomainError> {
    if items.is_empty() {
        return Ok(None);
    }
    let total = items.iter().try_fold(0_u64, |acc, item| {
        if item.kind == "folder" {
            return None;
        }
        acc.checked_add(item.size_bytes?)
    });
    total.map(safe_integer).transpose()
}

// reuse-ignore: IPC command wrapping state.resolve_clip_share and state.share.resolve for clipboard share card
/// LC-115: resolves the share behind a clipboard grant. A passcode in the grant
/// is used when the input supplies none; a verified passcode is kept in the grant.
#[tauri::command]
#[specta::specta]
pub async fn clip_share_open<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ClipShareOpenInputDto,
) -> Result<ClipShareOpenDto, IpcError> {
    require_scope(&window, WindowScope::WorkspaceOrClipPopup)?;
    timed_command(
        &state,
        SHARE_RESOLVE_OPERATION,
        |error| IpcError::share(error, SHARE_RESOLVE_OPERATION, "share.resolve_failed"),
        async {
            let grant = state.resolve_clip_share(
                &input.grant_id,
                window.label(),
                &input.expected_session_id,
            )?;
            let passcode = input.passcode.as_deref().or(grant.passcode.as_deref());
            let resolved = state
                .share
                .resolve(&input.expected_session_id, &grant.share_code, passcode)
                .await?;
            match resolved.outcome {
                ResolveOutcome::Ok(snapshot) => {
                    if let Some(code) = input.passcode.as_deref() {
                        state.remember_clip_share_passcode(
                            &input.grant_id,
                            window.label(),
                            &input.expected_session_id,
                            code,
                        );
                    }
                    let size_bytes = summary_size_bytes(&snapshot.items)?;
                    Ok(ClipShareOpenDto::Ok {
                        title: snapshot.title_label,
                        item_count: snapshot.items.len() as u32,
                        size_bytes,
                    })
                }
                ResolveOutcome::PasscodeRequired => Ok(ClipShareOpenDto::PasscodeRequired),
                ResolveOutcome::Unavailable { reason } => {
                    Ok(ClipShareOpenDto::Unavailable { reason })
                }
            }
        },
    )
    .await
}

// reuse-ignore: IPC command resolving a clipboard share grant and delegating to shared save_share
/// LC-115: saves every first-level item of the share behind a clipboard grant,
/// sharing `save_share` with `share_save`.
#[tauri::command]
#[specta::specta]
pub async fn clip_share_save<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ClipShareSaveInputDto,
) -> Result<ShareSavedDto, IpcError> {
    require_scope(&window, WindowScope::WorkspaceOrClipPopup)?;
    timed_command(&state, SHARE_SAVE_OPERATION, |error| error, async {
        let map_resolve =
            |error| IpcError::share(error, SHARE_RESOLVE_OPERATION, "share.resolve_failed");
        let grant = state
            .resolve_clip_share(&input.grant_id, window.label(), &input.expected_session_id)
            .map_err(map_resolve)?;
        let passcode = input.passcode.as_deref().or(grant.passcode.as_deref());
        let resolved = state
            .share
            .resolve(&input.expected_session_id, &grant.share_code, passcode)
            .await
            .map_err(map_resolve)?;
        let snapshot = match resolved.outcome {
            ResolveOutcome::Ok(snapshot) => snapshot,
            ResolveOutcome::PasscodeRequired => {
                return Err(map_resolve(DomainError::PasscodeRequired));
            }
            ResolveOutcome::Unavailable { .. } => {
                return Err(map_resolve(DomainError::ShareNotFound));
            }
        };
        if let Some(code) = input.passcode.as_deref() {
            state.remember_clip_share_passcode(
                &input.grant_id,
                window.label(),
                &input.expected_session_id,
                code,
            );
        }
        let (item_ids, item_names): (Vec<String>, Vec<String>) = snapshot
            .items
            .into_iter()
            .map(|item| (item.id, item.name))
            .unzip();
        save_share(
            &state,
            &input.expected_session_id,
            &input.request_id,
            &grant.share_code,
            passcode,
            item_ids,
            Some(item_names),
            input.target_folder_id,
            input.stay_in_shared,
        )
        .await
    })
    .await
}

// reuse-ignore: IPC command resolving a clipboard share grant and emitting it to workspace
/// LC-115: resolves the share grant, brings the main window
/// forward and emits `clipboard://open-share` to `workspace` ONLY.
#[tauri::command]
#[specta::specta]
pub async fn clip_share_view<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    app: AppHandle<R>,
    input: ClipShareViewInputDto,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::WorkspaceOrClipPopup)?;
    timed_command(
        &state,
        CLIP_SHARE_VIEW_OPERATION,
        |error| IpcError::share(error, CLIP_SHARE_VIEW_OPERATION, "share.resolve_failed"),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let value = state.resolve_clip_share(
                &input.grant_id,
                window.label(),
                &input.expected_session_id,
            )?;
            if let Some(workspace) = app.get_webview_window("workspace") {
                let _ = workspace.unminimize();
                let _ = workspace.show();
                let _ = workspace.set_focus();
            }
            let event = ClipShareOpenEventDto {
                share_code: value.share_code,
                passcode: value.passcode,
            };
            let _ = app.emit_to("workspace", "clipboard://open-share", &event);
            Ok(())
        },
    )
    .await
}

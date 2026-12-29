use mypikpak_core::share::{
    SHARE_BROWSE_OPERATION, SHARE_CREATE_OPERATION, SHARE_GET_OPERATION, SHARE_LIST_OPERATION,
    SHARE_RESOLVE_OPERATION, SHARE_REVOKE_OPERATION, SHARE_SAVE_OPERATION, SHARE_UPDATE_OPERATION,
};
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    share::{ShareId, ShareListQuery, ShareSort, ShareStatusFilter},
};
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    commands::page_snapshot::{load_page_snapshot, save_page_snapshot},
    ipc::{
        command::{WindowScope, reconcile_mutation_command, require_scope, timed_command},
        dto::{
            BatchResultsDto, DrivePageDto, ReconcileInputDto, ReconcileResultDto,
            ShareBrowseInputDto, ShareCopiedDto, ShareCopyInputDto, ShareCreateInputDto,
            ShareCreatedDto, ShareDetailDto, ShareGetInputDto, ShareIssueInputDto,
            ShareListInputDto, ShareListPageDto, ShareRecordDto, ShareResolveDto,
            ShareResolveInputDto, ShareRevokeInputDto, ShareSaveInputDto, ShareSavedDto,
            ShareSnapshotInputDto, ShareTicketDto, ShareUpdateInputDto, ShareUpdatedDto,
            batch_results,
        },
        error::IpcError,
    },
    wiring::AppState,
};

const SHARE_COPY_LINK_OPERATION: &str = "share.copy_link";
const SHARE_ISSUE_REVOKE_CONFIRMATION_OPERATION: &str = "share.issue_revoke_confirmation";
const SHARE_RECONCILE_MUTATION_OPERATION: &str = "share.reconcile_mutation";

fn write_error(
    state: &AppState,
    error: DomainError,
    operation: &'static str,
    session: &str,
    request: &str,
) -> IpcError {
    if error == DomainError::MutationUnknown {
        return match state.share.pending_receipt(session, request) {
            Ok(receipt) => IpcError::unknown(operation, Some(receipt.0), "share.mutation_unknown"),
            Err(error) => IpcError::share(error, operation, "share.mutation_failed"),
        };
    }
    IpcError::share(error, operation, "share.mutation_failed")
}

fn snapshot_key(filter: ShareStatusFilter, sort: ShareSort) -> String {
    let filter = match filter {
        ShareStatusFilter::All => "all",
        ShareStatusFilter::Active => "active",
        ShareStatusFilter::Expired => "expired",
    };
    let sort = match sort {
        ShareSort::Created => "created",
        ShareSort::Modified => "modified",
    };
    format!("shares:first:{filter}:{sort}")
}

fn clipboard_payload(url: &str, passcode: Option<&str>) -> Result<String, DomainError> {
    let fields: Vec<_> = [Some(url), passcode]
        .into_iter()
        .flatten()
        .filter(|field| !field.is_empty())
        .collect();
    if fields.is_empty()
        || fields
            .iter()
            .any(|value| value.len() > 4096 || value.chars().any(char::is_control))
    {
        return Err(DomainError::InvalidInput);
    }
    Ok(fields.join("\n"))
}

fn copy<R: Runtime>(
    window: &WebviewWindow<R>,
    state: &AppState,
    session: &str,
    url: &str,
    passcode: Option<&str>,
) -> Result<bool, IpcError> {
    let payload = clipboard_payload(url, passcode)?;
    state
        .share
        .with_current_session(session, || state.copy_share_text(window, &payload))
        .map_err(IpcError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn share_create<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ShareCreateInputDto,
) -> Result<ShareCreatedDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, SHARE_CREATE_OPERATION, |error| error, async {
        let detail = state
            .share
            .create(
                &input.expected_session_id,
                &input.request_id,
                input.entry_ids,
                input.expiration,
                input.require_password,
            )
            .await
            .map_err(|error| {
                write_error(
                    &state,
                    error,
                    SHARE_CREATE_OPERATION,
                    &input.expected_session_id,
                    &input.request_id,
                )
            })?;
        let detail = ShareDetailDto::try_from(detail).map_err(|error| {
            IpcError::share(error, SHARE_CREATE_OPERATION, "share.mutation_failed")
        })?;
        let clipboard_copied = state.share.copy_creation_once(
            &input.expected_session_id,
            &input.request_id,
            || {
                clipboard_payload(&detail.share_url, detail.passcode.as_deref())
                    .is_ok_and(|payload| state.copy_share_text(&window, &payload))
            },
        )?;
        Ok(ShareCreatedDto {
            detail,
            clipboard_copied,
        })
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn share_copy_link<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ShareCopyInputDto,
) -> Result<ShareCopiedDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, SHARE_COPY_LINK_OPERATION, |error| error, async {
        Ok(ShareCopiedDto {
            copied: copy(
                &window,
                &state,
                &input.expected_session_id,
                &input.share_url,
                input.passcode.as_deref(),
            )?,
        })
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn share_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ShareListInputDto,
) -> Result<ShareListPageDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let message = if input.cursor.is_some() {
        "share.append_failed"
    } else {
        "share.load_failed"
    };
    let expected = input.expected_session_id.clone();
    let first_page = input.cursor.is_none();
    let filter = input.status_filter;
    let sort = input.sort_key.unwrap_or_default();
    let result = state
        .share
        .list(
            &expected,
            ShareListQuery {
                filter: input.status_filter,
                sort,
                cursor: input.cursor,
            },
        )
        .await
        .and_then(ShareListPageDto::try_from);
    if first_page
        && let Ok(page) = &result
        && let Ok(payload) = serde_json::to_string(&page.clone().into_snapshot())
    {
        save_page_snapshot(
            state.inner(),
            &expected,
            &snapshot_key(filter, sort),
            payload,
        )
        .await;
    }
    result.map_err(|error| IpcError::share(error, SHARE_LIST_OPERATION, message))
}

#[tauri::command]
#[specta::specta]
pub async fn share_snapshot<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ShareSnapshotInputDto,
) -> Result<Option<ShareListPageDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let key = snapshot_key(input.status_filter, input.sort_key.unwrap_or_default());
    let payload = load_page_snapshot(state.inner(), &input.expected_session_id, &key).await;
    Ok(payload.and_then(|json| serde_json::from_str::<ShareListPageDto>(&json).ok()))
}

#[tauri::command]
#[specta::specta]
pub async fn share_get<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ShareGetInputDto,
) -> Result<ShareDetailDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    state
        .share
        .get(&input.expected_session_id, ShareId(input.share_id))
        .await
        .and_then(ShareDetailDto::try_from)
        .map_err(|error| IpcError::share(error, SHARE_GET_OPERATION, "share.details_failed"))
}

#[tauri::command]
#[specta::specta]
pub async fn share_update<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ShareUpdateInputDto,
) -> Result<ShareUpdatedDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, SHARE_UPDATE_OPERATION, |error| error, async {
        let record = state
            .share
            .update(
                &input.expected_session_id,
                &input.request_id,
                ShareId(input.share_id),
                input.expiration,
            )
            .await
            .and_then(ShareRecordDto::try_from)
            .map_err(|error| {
                write_error(
                    &state,
                    error,
                    SHARE_UPDATE_OPERATION,
                    &input.expected_session_id,
                    &input.request_id,
                )
            })?;
        Ok(ShareUpdatedDto { record })
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn share_issue_revoke_confirmation<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ShareIssueInputDto,
) -> Result<ShareTicketDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        SHARE_ISSUE_REVOKE_CONFIRMATION_OPERATION,
        |error| error,
        async {
            let ticket = state
                .share
                .issue_revoke_confirmation(&input.expected_session_id, input.share_ids)
                .map_err(|error| {
                    IpcError::share(
                        error,
                        SHARE_ISSUE_REVOKE_CONFIRMATION_OPERATION,
                        "share.mutation_failed",
                    )
                })?;
            Ok(ShareTicketDto {
                confirmation_token: ticket.token,
                share_ids: ticket.share_ids.into_iter().map(|id| id.0).collect(),
            })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn share_revoke<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ShareRevokeInputDto,
) -> Result<BatchResultsDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, SHARE_REVOKE_OPERATION, |error| error, async {
        let results = state
            .share
            .revoke(&input.expected_session_id, &input.confirmation_token)
            .await
            .map_err(|error| {
                IpcError::share(error, SHARE_REVOKE_OPERATION, "share.mutation_failed")
            })?;
        Ok(BatchResultsDto {
            results: batch_results(results),
        })
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn share_reconcile_mutation<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ReconcileInputDto,
) -> Result<ReconcileResultDto, IpcError> {
    let share = state.share.clone();
    reconcile_mutation_command(
        &window,
        &state,
        SHARE_RECONCILE_MUTATION_OPERATION,
        input,
        move |expected_session_id, receipt| async move {
            share.reconcile(&expected_session_id, receipt).await
        },
        |error| {
            IpcError::share(
                error,
                SHARE_RECONCILE_MUTATION_OPERATION,
                "share.reconcile_failed",
            )
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn share_resolve_code<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ShareResolveInputDto,
) -> Result<ShareResolveDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    state
        .share
        .resolve(
            &input.expected_session_id,
            &input.share_code,
            input.passcode.as_deref(),
        )
        .await
        .and_then(ShareResolveDto::try_from)
        .map_err(|error| IpcError::share(error, SHARE_RESOLVE_OPERATION, "share.resolve_failed"))
}

// reuse-ignore: shared desktop adapter translating DTO target fields and mapping errors for share_save and clip_share_save
#[allow(clippy::too_many_arguments)]
pub(crate) async fn save_share(
    state: &AppState,
    expected_session_id: &str,
    request_id: &str,
    share_code: &str,
    passcode: Option<&str>,
    item_ids: Vec<String>,
    item_names: Option<Vec<String>>,
    target_folder_id: Option<String>,
    stay_in_shared: bool,
) -> Result<ShareSavedDto, IpcError> {
    let target = if stay_in_shared {
        mypikpak_domain::share::SaveTarget::Landing
    } else {
        target_folder_id
            .map(|id| mypikpak_domain::share::SaveTarget::Folder(EntryId(id)))
            .unwrap_or(mypikpak_domain::share::SaveTarget::Root)
    };
    let saved = state
        .share
        .save(
            expected_session_id,
            request_id,
            share_code,
            passcode,
            item_ids,
            item_names,
            target,
        )
        .await
        .map_err(|error| {
            write_error(
                state,
                error,
                SHARE_SAVE_OPERATION,
                expected_session_id,
                request_id,
            )
        })?;
    Ok(ShareSavedDto::from(saved))
}

#[tauri::command]
#[specta::specta]
pub async fn share_browse<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ShareBrowseInputDto,
) -> Result<DrivePageDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let parent = input.parent_id.map(EntryId);
    state
        .share
        .browse(
            &input.expected_session_id,
            &input.handle,
            parent.as_ref(),
            input.cursor.as_deref(),
        )
        .await
        .and_then(DrivePageDto::try_from)
        .map_err(|error| IpcError::share(error, SHARE_BROWSE_OPERATION, "share.resolve_failed"))
}

#[tauri::command]
#[specta::specta]
pub async fn share_save<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ShareSaveInputDto,
) -> Result<ShareSavedDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, SHARE_SAVE_OPERATION, |error| error, async {
        save_share(
            &state,
            &input.expected_session_id,
            &input.request_id,
            &input.share_code,
            input.passcode.as_deref(),
            input.item_ids,
            input.item_names,
            input.target_folder_id,
            input.stay_in_shared,
        )
        .await
    })
    .await
}

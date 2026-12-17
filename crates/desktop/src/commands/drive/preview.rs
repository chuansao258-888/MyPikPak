use super::*;
use crate::{
    limits::HANDLES_MAX_ENTRIES,
    platform::diag::{DiagEvent, LogLevel, log_event},
};

#[tauri::command]
#[specta::specta]
pub async fn drive_folder_previews<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveFolderPreviewsInputDto,
) -> Result<std::collections::HashMap<String, Vec<DrivePreviewChildDto>>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    if input.folder_ids.len() > 100 {
        return Err(IpcError::drive(
            mypikpak_domain::error::DomainError::InvalidInput,
            DriveContext::Initial,
            LIST_OPERATION,
        ));
    }
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))?;
    let search = state.search.clone();
    run_blocking(move || {
        let ids = input
            .folder_ids
            .into_iter()
            .map(EntryId)
            .collect::<Vec<_>>();
        Ok(search
            .folder_previews(&input.expected_session_id, &ids)
            .into_iter()
            .map(|(id, children)| {
                (
                    id,
                    children
                        .into_iter()
                        .map(|child| DrivePreviewChildDto {
                            id: child.entry_id,
                            category: child.category,
                            modified_at: child.modified_at,
                        })
                        .collect(),
                )
            })
            .collect())
    })
    .await
    .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn drive_thumbnail_handles<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveThumbnailHandlesInputDto,
) -> Result<Vec<DriveThumbnailHandleDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    issue_thumbnail_handles(&state, window.label(), &input).await
}

/// THC-S14: for the grid rendition each entry is classified first (memory or
/// disk bytes → handle; a known valid CDN link → the page loads it directly;
/// else today's handle path), so a Direct tile gets no handle, no prepare
/// ticket and no Rust byte fetch. `retry: true` entries get a handle and
/// report the link the host issued for them as dead (PR-4). The large
/// rendition keeps the pre-S14 path unchanged. The signed URL is exposed only
/// at the DTO edge (amended THC-B08) and never in a log line.
pub async fn issue_thumbnail_handles(
    state: &AppState,
    window_label: &str,
    input: &DriveThumbnailHandlesInputDto,
) -> Result<Vec<DriveThumbnailHandleDto>, IpcError> {
    if !state.thumbnails.has_remote() {
        return Ok(Vec::new());
    }
    // TL-PR-9: one call registers at most 500 tickets; the excess is ignored.
    let dropped = input.entries.len().saturating_sub(HANDLES_MAX_ENTRIES);
    let taken = &input.entries[..input.entries.len().min(HANDLES_MAX_ENTRIES)];
    if dropped > 0 {
        let dropped_value = dropped.to_string();
        let max_value = HANDLES_MAX_ENTRIES.to_string();
        log_event(
            LogLevel::Warn,
            "thumb",
            &DiagEvent {
                op: "thumb.handles",
                code: "capped",
                elapsed_ms: None,
                fields: &[
                    ("dropped", dropped_value.as_str()),
                    ("max", max_value.as_str()),
                ],
            },
        );
    }
    let requested = taken.len();
    let size = match input.size {
        Some(crate::ipc::dto::drive::DriveThumbnailSizeDto::Large) => {
            mypikpak_core::thumbnails::ThumbnailSize::Large
        }
        None => mypikpak_core::thumbnails::ThumbnailSize::Grid,
    };
    let grid = size == mypikpak_core::thumbnails::ThumbnailSize::Grid;
    let mut choices: Vec<mypikpak_core::thumbnails::DirectChoice> = Vec::new();
    let account = if grid {
        let items: Vec<mypikpak_core::thumbnails::DirectItem> = taken
            .iter()
            .map(|item| mypikpak_core::thumbnails::DirectItem {
                entry_id: EntryId(item.entry_id.clone()),
                modified_at: item.modified_at.clone(),
                retry: item.retry.unwrap_or(false),
                upgrade: item.upgrade.unwrap_or(false),
            })
            .collect();
        let (account, classified) = state
            .thumbnails
            .classify_direct_sized(&input.expected_session_id, &items, size)
            .await
            .map_err(|error| prepare_failed(error, requested))?;
        // PR-4: a retry entry reports the direct link this host issued for it
        // (memory link invalidated, persisted row conditionally retired).
        for item in taken.iter().filter(|item| item.retry.unwrap_or(false)) {
            let Some(dead) = state.thumbnail_handles.take_direct_link(
                window_label,
                &input.expected_session_id,
                &item.entry_id,
            ) else {
                continue;
            };
            let _ = state
                .thumbnails
                .report_dead_link(&account, &EntryId(item.entry_id.clone()), dead)
                .await;
        }
        choices = classified;
        account
    } else {
        let items: Vec<(EntryId, Option<String>)> = taken
            .iter()
            .map(|item| (EntryId(item.entry_id.clone()), item.modified_at.clone()))
            .collect();
        prepare_batch(state, input, &items, requested, size).await?
    };
    // Per entry: a Direct choice answers with the signed CDN URL (remembered
    // so a later retry can report it dead); everything else keeps a handle.
    let mut out: Vec<Option<DriveThumbnailHandleDto>> = (0..taken.len()).map(|_| None).collect();
    let mut handle_slots: Vec<usize> = Vec::new();
    let mut prepare_items: Vec<(EntryId, Option<String>)> = Vec::new();
    let mut direct = 0usize;
    for index in 0..taken.len() {
        let choice = if grid {
            choices[index].clone()
        } else {
            mypikpak_core::thumbnails::DirectChoice::Remote
        };
        // THC-S16: an upgrade entry answered non-Direct gets no DTO entry, no
        // new handle and no prepare (its existing handle is still live; the
        // UI treats the missing entry as "keep").
        let upgrade = grid && taken[index].upgrade.unwrap_or(false);
        match choice {
            mypikpak_core::thumbnails::DirectChoice::Direct(url) => {
                // The DTO edge is the only exposure point (PR-5).
                let exposed = url.expose().to_owned();
                state.thumbnail_handles.remember_direct_link(
                    window_label,
                    &input.expected_session_id,
                    &taken[index].entry_id,
                    mypikpak_domain::settings::SecretText::new(exposed.clone()),
                );
                out[index] = Some(DriveThumbnailHandleDto {
                    entry_id: taken[index].entry_id.clone(),
                    url: exposed,
                });
                direct += 1;
            }
            mypikpak_core::thumbnails::DirectChoice::Cached if !upgrade => {
                handle_slots.push(index);
            }
            mypikpak_core::thumbnails::DirectChoice::Remote if !upgrade => {
                handle_slots.push(index);
                prepare_items.push((
                    EntryId(taken[index].entry_id.clone()),
                    taken[index].modified_at.clone(),
                ));
            }
            // An upgrade answered Cached/Remote (core never answers Cached
            // for upgrades; the guard keeps the two layers independent).
            _ => {}
        }
    }
    // THC-S14: the background prepare runs only for the Remote items, so a
    // Direct tile costs no ticket and no DRV-05. (For large this is every
    // item, exactly the pre-S14 behaviour.)
    // The large path already ran its one prepare above.
    if grid && !prepare_items.is_empty() {
        prepare_batch(state, input, &prepare_items, requested, size).await?;
    }
    for index in handle_slots {
        let entry_id = EntryId(taken[index].entry_id.clone());
        let cancel_token = ThumbnailCancelToken::default();
        if let Some(handle) = state.thumbnail_handles.insert_sized(
            window_label,
            &input.expected_session_id,
            account.clone(),
            entry_id.clone(),
            taken[index].modified_at.clone(),
            size,
            cancel_token,
        ) {
            out[index] = Some(DriveThumbnailHandleDto {
                entry_id: entry_id.0,
                url: thumb_handle_url(&handle),
            });
        }
    }
    let issued = out.iter().filter(|slot| slot.is_some()).count();
    let requested_value = requested.to_string();
    let issued_value = issued.to_string();
    let direct_value = direct.to_string();
    log_event(
        LogLevel::Debug,
        "thumb",
        &DiagEvent {
            op: "thumb.handles",
            code: "issued",
            elapsed_ms: None,
            fields: &[
                ("requested", requested_value.as_str()),
                ("issued", issued_value.as_str()),
                ("direct", direct_value.as_str()),
            ],
        },
    );
    Ok(out.into_iter().flatten().collect())
}

/// THC-B13 error mapping kept for the background prepare (and, on the grid
/// path, the classify that replaces its first half): counters-only diag.
fn prepare_failed(error: mypikpak_domain::error::DomainError, requested: usize) -> IpcError {
    let count = requested.to_string();
    let err = format!("{error:?}");
    log_event(
        LogLevel::Warn,
        "thumb",
        &DiagEvent {
            op: "thumb.prepare_batch",
            code: "err",
            elapsed_ms: None,
            fields: &[("count", count.as_str()), ("err", err.as_str())],
        },
    );
    IpcError::drive(error, DriveContext::Initial, LIST_OPERATION)
}

async fn prepare_batch(
    state: &AppState,
    input: &DriveThumbnailHandlesInputDto,
    items: &[(EntryId, Option<String>)],
    requested: usize,
    size: mypikpak_core::thumbnails::ThumbnailSize,
) -> Result<mypikpak_domain::session::AccountScope, IpcError> {
    state
        .thumbnails
        .prepare_batch_sized(&input.expected_session_id, items, size)
        .await
        .map_err(|error| prepare_failed(error, requested))
}

#[tauri::command]
#[specta::specta]
pub async fn drive_cancel_thumbnails<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveCancelThumbnailsInputDto,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let count = input.entry_ids.len();
    let ids: Vec<EntryId> = input.entry_ids.into_iter().map(EntryId).collect();
    state.thumbnail_handles.cancel_entries(window.label(), &ids);
    let count_value = count.to_string();
    log_event(
        LogLevel::Debug,
        "thumb",
        &DiagEvent {
            op: "thumb.handles",
            code: "cancelled",
            elapsed_ms: None,
            fields: &[("count", count_value.as_str())],
        },
    );
    state
        .thumbnails
        .cancel_entries(&input.expected_session_id, &ids)
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn drive_get<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveGetInputDto,
) -> Result<DriveEntryDetailDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    if input.local_only {
        return state
            .search
            .local_detail_for_session(&input.expected_session_id, &input.entry_id)
            .and_then(DriveEntryDetailDto::try_from)
            .map_err(|error| IpcError::drive(error, DriveContext::Details, GET_OPERATION));
    }
    state
        .drive
        .get_entry(&input.expected_session_id, &EntryId(input.entry_id))
        .await
        .and_then(DriveEntryDetailDto::try_from)
        .map_err(|error| IpcError::drive(error, DriveContext::Details, GET_OPERATION))
}

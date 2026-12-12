use std::{collections::HashSet, time::Instant};

use mypikpak_domain::{
    error::DomainError,
    playback::{HistoryClearScope, HistoryClearToken, HistoryFilter},
};
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    commands::page_snapshot::{load_page_snapshot, save_page_snapshot},
    ipc::{
        access,
        dto::{
            HistoryEntryDto, PlayHistoryClearInputDto, PlayHistoryClearResultDto,
            PlayHistoryClearTokenDto, PlayHistoryDeleteInputDto,
            PlayHistoryIssueClearTokenInputDto, PlayHistoryListInputDto, PlayHistoryListResultDto,
            PlayHistorySnapshotInputDto,
        },
        error::IpcError,
    },
    wiring::AppState,
};

/// TOP-PR-8: one delete request covers at most this many file ids; more is `invalid_input`.
const HISTORY_DELETE_MAX_ENTRIES: usize = 5_000;

fn snapshot_key(filter: HistoryFilter) -> &'static str {
    match filter {
        HistoryFilter::All => "history:all",
        HistoryFilter::Resumable => "history:resumable",
        HistoryFilter::Unavailable => "history:unavailable",
    }
}

fn snapshot_payload(page: &PlayHistoryListResultDto) -> Option<String> {
    let mut safe = page.clone();
    for entry in &mut safe.entries {
        entry.thumbnail = None;
    }
    serde_json::to_string(&safe).ok()
}

fn matches_history_filter(entry: &HistoryEntryDto, filter: HistoryFilter) -> bool {
    match filter {
        HistoryFilter::All => true,
        HistoryFilter::Resumable => {
            entry.available
                && entry.play_seconds > 0
                && (entry.play_seconds as u128 * 100) < (entry.play_duration as u128 * 99)
        }
        HistoryFilter::Unavailable => !entry.available,
    }
}

async fn first_history_page(
    state: &AppState,
    expected_session_id: &str,
) -> Result<(Vec<HistoryEntryDto>, Option<String>), DomainError> {
    let page = state
        .play_history
        .list_server_page(expected_session_id, None)
        .await?;
    Ok((
        page.events
            .into_iter()
            .map(HistoryEntryDto::from_server)
            .collect(),
        page.next_page_token,
    ))
}

/// TOP-1: one first-page read fills all three filter snapshots (shared by clear and delete,
/// replacing the three repeated reads the old clear path made).
async fn refresh_history_snapshots(
    state: &AppState,
    expected_session_id: &str,
    events: &[HistoryEntryDto],
    next_page_token: Option<&str>,
) -> PlayHistoryListResultDto {
    let mut refreshed = PlayHistoryListResultDto {
        entries: Vec::new(),
        next_cursor: None,
        next_page_token: next_page_token.map(str::to_owned),
    };
    for filter in [
        HistoryFilter::All,
        HistoryFilter::Resumable,
        HistoryFilter::Unavailable,
    ] {
        let dto = PlayHistoryListResultDto {
            entries: events
                .iter()
                .filter(|entry| matches_history_filter(entry, filter))
                .cloned()
                .collect(),
            next_cursor: None,
            next_page_token: next_page_token.map(str::to_owned),
        };
        if filter == HistoryFilter::All {
            refreshed = dto.clone();
        }
        if let Some(payload) = snapshot_payload(&dto) {
            save_page_snapshot(state, expected_session_id, snapshot_key(filter), payload).await;
        }
    }
    refreshed
}

/// AUD-R03: the server write of clear / delete has committed (the returned
/// `historyClearEpoch` is real), so a failing confirming first-page read must not
/// misreport the command. Rebuild from the cached pages instead: a full clear
/// empties all three snapshots; an id-scoped change filters each readable page by
/// file id, keeping non-target rows and the page's own cursor. Unreadable pages
/// are skipped, never fabricated. Returns the `history:all` rows (or an empty
/// supplement) for the command DTO.
async fn fallback_after_committed_write(
    state: &AppState,
    expected_session_id: &str,
    removed: Option<&[String]>,
) -> PlayHistoryListResultDto {
    let removed_ids = removed.map(|ids| ids.iter().cloned().collect::<HashSet<String>>());
    let mut fallback = PlayHistoryListResultDto {
        entries: Vec::new(),
        next_cursor: None,
        next_page_token: None,
    };
    for filter in [
        HistoryFilter::All,
        HistoryFilter::Resumable,
        HistoryFilter::Unavailable,
    ] {
        let page = match &removed_ids {
            None => fallback.clone(),
            Some(ids) => {
                let cached = load_page_snapshot(state, expected_session_id, snapshot_key(filter))
                    .await
                    .and_then(|json| serde_json::from_str::<PlayHistoryListResultDto>(&json).ok());
                let Some(mut cached) = cached else { continue };
                cached
                    .entries
                    .retain(|entry| !ids.contains(&entry.entry_id));
                if filter == HistoryFilter::All {
                    fallback = cached.clone();
                }
                cached
            }
        };
        if let Some(payload) = snapshot_payload(&page) {
            save_page_snapshot(state, expected_session_id, snapshot_key(filter), payload).await;
        }
    }
    fallback
}

#[tauri::command]
#[specta::specta]
pub async fn play_history_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlayHistoryListInputDto,
) -> Result<PlayHistoryListResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let epoch_before_read = state.play_history.clear_epoch_value();
    let result = if state.play_history.has_remote() {
        state
            .play_history
            .list_server_page(&input.expected_session_id, input.page_token.as_deref())
            .await
            .map(|page| {
                let entries = page
                    .events
                    .into_iter()
                    .map(HistoryEntryDto::from_server)
                    .filter(|entry| matches_history_filter(entry, input.filter))
                    .collect();
                PlayHistoryListResultDto {
                    entries,
                    next_cursor: None,
                    next_page_token: page.next_page_token,
                }
            })
            .map_err(|error| IpcError::playback(error, "play_history_list"))
    } else {
        Err(IpcError::playback(
            mypikpak_domain::error::DomainError::UnsupportedCapability,
            "play_history_list",
        ))
    };
    state.diag_report("play_history_list", started, &result);
    // TOP-PR-4: a delete/clear that landed while this page was in flight makes the read
    // stale; saving it would resurrect removed rows in the snapshot, so skip the write.
    let epoch_stale = epoch_before_read != state.play_history.clear_epoch_value();
    if input.after.is_none()
        && input.page_token.is_none()
        && !epoch_stale
        && let Ok(page) = &result
        && let Some(payload) = snapshot_payload(page)
    {
        save_page_snapshot(
            state.inner(),
            &input.expected_session_id,
            snapshot_key(input.filter),
            payload,
        )
        .await;
    }
    result
}

#[tauri::command]
#[specta::specta]
pub async fn play_history_snapshot<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlayHistorySnapshotInputDto,
) -> Result<Option<PlayHistoryListResultDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let payload = load_page_snapshot(
        state.inner(),
        &input.expected_session_id,
        snapshot_key(input.filter),
    )
    .await;
    Ok(payload.and_then(|json| serde_json::from_str(&json).ok()))
}

#[tauri::command]
#[specta::specta]
pub async fn play_history_issue_clear_token<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlayHistoryIssueClearTokenInputDto,
) -> Result<PlayHistoryClearTokenDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = if state.play_history.has_remote() {
        state
            .play_history
            .issue_server_clear_token(&input.expected_session_id, input.scope.clone())
            .await
    } else {
        Err(mypikpak_domain::error::DomainError::UnsupportedCapability)
    }
    .map(|(token, affected_count)| PlayHistoryClearTokenDto {
        token: token.expose().to_owned(),
        scope: input.scope,
        affected_count,
    })
    .map_err(|error| IpcError::playback(error, "play_history_issue_clear_token"));
    state.diag_report("play_history_issue_clear_token", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn play_history_clear<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlayHistoryClearInputDto,
) -> Result<PlayHistoryClearResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let token = HistoryClearToken::new(input.token);
    let result = if state.play_history.has_remote() {
        match state
            .play_history
            .clear_server(&input.expected_session_id, input.scope.clone(), &token)
            .await
        {
            Ok((_, history_clear_epoch)) => {
                let page = match first_history_page(state.inner(), &input.expected_session_id).await
                {
                    Ok((events, next_page_token)) => Ok(refresh_history_snapshots(
                        state.inner(),
                        &input.expected_session_id,
                        &events,
                        next_page_token.as_deref(),
                    )
                    .await),
                    // A session switch keeps its own meaning even after the write.
                    Err(DomainError::SessionChanged) => Err(IpcError::playback(
                        DomainError::SessionChanged,
                        "play_history_clear",
                    )),
                    // AUD-R03: the clear landed; the confirming read is a supplement,
                    // not a precondition, so fall back to the cached pages.
                    Err(_) => Ok(fallback_after_committed_write(
                        state.inner(),
                        &input.expected_session_id,
                        match &input.scope {
                            HistoryClearScope::All => None,
                            HistoryClearScope::Entry(id) => Some(std::slice::from_ref(&id.0)),
                        },
                    )
                    .await),
                };
                page.map(|page| PlayHistoryClearResultDto {
                    entries: page.entries,
                    next_page_token: page.next_page_token,
                    history_clear_epoch,
                })
            }
            Err(error) => Err(IpcError::playback(error, "play_history_clear")),
        }
    } else {
        Err(IpcError::playback(
            mypikpak_domain::error::DomainError::UnsupportedCapability,
            "play_history_clear",
        ))
    };
    state.diag_report("play_history_clear", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn play_history_delete<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlayHistoryDeleteInputDto,
) -> Result<PlayHistoryClearResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let invalid = || {
        IpcError::playback(
            mypikpak_domain::error::DomainError::InvalidInput,
            "play_history_delete",
        )
    };
    let mut seen = HashSet::new();
    let mut entry_ids = Vec::new();
    let mut has_blank = false;
    for id in input.entry_ids {
        if id.trim().is_empty() {
            has_blank = true;
            continue;
        }
        if seen.insert(id.clone()) {
            entry_ids.push(id);
        }
    }
    let result =
        if has_blank || entry_ids.is_empty() || entry_ids.len() > HISTORY_DELETE_MAX_ENTRIES {
            Err(invalid())
        } else if !state.play_history.has_remote() {
            // TOP-PR-12: same gate and diagnostics as list / clear.
            Err(IpcError::playback(
                mypikpak_domain::error::DomainError::UnsupportedCapability,
                "play_history_delete",
            ))
        } else {
            match state
                .play_history
                .delete_server_entries(&input.expected_session_id, &entry_ids)
                .await
            {
                Ok((_, history_clear_epoch)) => {
                    let page =
                        match first_history_page(state.inner(), &input.expected_session_id).await {
                            Ok((events, next_page_token)) => Ok(refresh_history_snapshots(
                                state.inner(),
                                &input.expected_session_id,
                                &events,
                                next_page_token.as_deref(),
                            )
                            .await),
                            Err(DomainError::SessionChanged) => Err(IpcError::playback(
                                DomainError::SessionChanged,
                                "play_history_delete",
                            )),
                            // AUD-R03: same as clear — the deletion is committed, so the
                            // failed confirming read falls back to the cached pages.
                            Err(_) => Ok(fallback_after_committed_write(
                                state.inner(),
                                &input.expected_session_id,
                                Some(entry_ids.as_slice()),
                            )
                            .await),
                        };
                    page.map(|page| PlayHistoryClearResultDto {
                        entries: page.entries,
                        next_page_token: page.next_page_token,
                        history_clear_epoch,
                    })
                }
                Err(error) => {
                    // TOP-PR-5: a batch failed → stop, still try one best-effort refresh so the
                    // snapshots match the server, then report the failure.
                    if let Ok((events, next_page_token)) =
                        first_history_page(state.inner(), &input.expected_session_id).await
                    {
                        refresh_history_snapshots(
                            state.inner(),
                            &input.expected_session_id,
                            &events,
                            next_page_token.as_deref(),
                        )
                        .await;
                    }
                    Err(IpcError::playback(error, "play_history_delete"))
                }
            }
        };
    state.diag_report("play_history_delete", started, &result);
    result
}

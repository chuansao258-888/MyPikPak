use super::*;
use crate::ipc::command::{run_blocking, timed_command};
use crate::ipc::dto::library::*;
use crate::wiring::{CandidatePictureHandle, ThumbnailHandleRegistry, thumb_handle_url};
use mypikpak_core::library::{ScrapeJobEvent, ScrapePlacement, write::WritePorts};
use mypikpak_core::thumbnails::ThumbnailCancelToken;
use tauri::Emitter;
use tokio::sync::mpsc::unbounded_channel;

const SCRAPE_PREVIEW_OPERATION: &str = "library_scrape_preview";
const SCRAPE_STATUS_OPERATION: &str = "library_scrape_status";
const SCRAPE_RESULTS_OPERATION: &str = "library_scrape_results";
const SCRAPE_RETRY_OPERATION: &str = "library_scrape_retry";
const SCRAPE_CHOOSE_OPERATION: &str = "library_scrape_choose";
const SCRAPE_CANCEL_OPERATION: &str = "library_scrape_cancel";
const SCRAPE_COMMIT_OPERATION: &str = "library_scrape_commit";
const SUBTITLE_ENQUEUE_OPERATION: &str = "library_subtitle_enqueue";
const WRITE_RETRY_OPERATION: &str = "library_write_retry";
const WRITE_DISCARD_OPERATION: &str = "library_write_discard";
const CANDIDATE_PICTURES_OPERATION: &str = "library_candidate_pictures";
const WORK_LENGTH_OPERATION: &str = "library_work_length";

pub(super) fn writes<R: Runtime>(
    window: WebviewWindow<R>,
    state: &AppState,
) -> Result<WritePorts, IpcError> {
    let runtime = state
        .scrape
        .as_ref()
        .ok_or(DomainError::UnsupportedCapability)?;
    let (tx, mut rx) = unbounded_channel();
    state.tasks.spawn(
        "library.write_progress",
        mypikpak_core::tasks::TaskScope::Global,
        async move {
            while let Some(event) = rx.recv().await {
                if window
                    .emit_to(
                        window.label(),
                        "library://write-progress",
                        LibraryWriteProgressDto::from(event),
                    )
                    .is_err()
                {
                    break;
                }
            }
        },
    );
    Ok(runtime.ports(tx))
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_preview<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapePreviewInput,
) -> Result<LibraryPreviewDto, IpcError> {
    let s = input.expected_session_id.clone();
    let svc = service(&window, &state, &s)?;
    timed_command(
        &state,
        SCRAPE_PREVIEW_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            if input.request_id.trim().is_empty() || input.request_id.len() > 128 {
                return Err(DomainError::InvalidInput);
            }
            let runtime = state
                .scrape
                .as_ref()
                .ok_or(DomainError::UnsupportedCapability)?;
            let placement = match input.placement {
                LibraryScrapePlacementDto::Front => ScrapePlacement::Front,
                LibraryScrapePlacementDto::Back => ScrapePlacement::Back,
            };
            let (tx, mut rx) = unbounded_channel();
            let started = {
                let mut slot = mypikpak_core::sync::lock(&state.preview_job);
                let started = svc.preview_ordered_placed(
                    &s,
                    &input.request_id,
                    input.folder_ids.clone(),
                    placement,
                    runtime.queue.clone(),
                    tx,
                )?;
                if started.created {
                    *slot = Some((s.clone(), input.request_id.clone(), started.job_id.clone()));
                }
                started
            };
            if !started.created {
                return Ok(LibraryPreviewDto {
                    job_id: started.job_id,
                });
            }
            let account = state.session.committed_account(&s)?;
            let scope = state.tasks.account_scope(&account);
            let job_id = started.job_id;
            state
                .tasks
                .spawn("library.preview_progress", scope, async move {
                    while let Some(event) = rx.recv().await {
                        let sent = match event {
                            ScrapeJobEvent::Stage(event) => window.emit_to(
                                window.label(),
                                "library://scrape-stage",
                                LibraryScrapeStageEventDto::from(event),
                            ),
                            ScrapeJobEvent::Outcome(event) => window.emit_to(
                                window.label(),
                                "library://scrape-progress",
                                LibraryScrapeProgressDto::from(event),
                            ),
                        };
                        if sent.is_err() {
                            return;
                        }
                    }
                });
            Ok(LibraryPreviewDto { job_id })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_status<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeStatusInput,
) -> Result<LibraryScrapeStatusDto, IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    timed_command(
        &state,
        SCRAPE_STATUS_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            svc.preview_status(s, input.job_id.as_deref())
                .map(Into::into)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_results<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeResultsInput,
) -> Result<LibraryScrapeResultsDto, IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    timed_command(
        &state,
        SCRAPE_RESULTS_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            svc.preview_results(s, &input.job_id, input.cursor.as_deref(), input.limit)
                .map(Into::into)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_retry<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeRetryInput,
) -> Result<(), IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    timed_command(
        &state,
        SCRAPE_RETRY_OPERATION,
        |error: DomainError| IpcError::from(error),
        async { svc.retry_preview(s, &input.job_id, input.folder_ids) },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_choose<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeChooseInput,
) -> Result<(), IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    timed_command(
        &state,
        SCRAPE_CHOOSE_OPERATION,
        |error: DomainError| IpcError::from(error),
        async { svc.choose(s, &input.job_id, &input.folder_id, &input.candidate_id) },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_candidate_pictures<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryCandidatePicturesInput,
) -> Result<LibraryCandidatePicturesDto, IpcError> {
    let s = input.expected_session_id.clone();
    let (svc, account) = service_of_account(&window, &state, &s)?;
    let handles = state.thumbnail_handles.clone();
    let window_label = window.label().to_owned();
    let job_id = input.job_id;
    let folder_id = input.folder_id;
    timed_command(
        &state,
        CANDIDATE_PICTURES_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let presence = {
                let svc = svc.clone();
                let session = s.clone();
                let job_id = job_id.clone();
                let folder_id = folder_id.clone();
                run_blocking(move || svc.candidate_cover_presence(&session, &job_id, &folder_id))
                    .await?
            };
            let pictures = presence
                .into_iter()
                .map(|(candidate_id, has_cover)| {
                    let url = candidate_picture_url(
                        &handles,
                        &window_label,
                        &s,
                        account.clone(),
                        CandidatePictureHandle {
                            job_id: job_id.clone(),
                            folder_id: folder_id.clone(),
                            candidate_id: candidate_id.clone(),
                        },
                        has_cover,
                    );
                    LibraryCandidatePictureDto { candidate_id, url }
                })
                .collect();
            Ok(LibraryCandidatePicturesDto { pictures })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_work_length<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryWorkLengthInput,
) -> Result<LibraryWorkLengthDto, IpcError> {
    let session = input.expected_session_id;
    let (svc, account) = service_of_account(&window, &state, &session)?;
    let playback = state.playback.clone();
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        WORK_LENGTH_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let folder_id = input.folder_id;
            let main = {
                let svc = svc.clone();
                let session = session.clone();
                let folder_id = folder_id.clone();
                run_blocking(move || svc.main_video(&session, &folder_id)).await?
            };
            let Some(main) = main else {
                return Ok(LibraryWorkLengthDto { minutes: None });
            };
            let duration_ms = playback
                .resolve_duration_ms(&account, &main.entry_id)
                .await?;
            state_ref.session.committed_account(&session)?;
            Ok(LibraryWorkLengthDto {
                minutes: rounded_minutes(duration_ms),
            })
        },
    )
    .await
}

fn rounded_minutes(duration_ms: u64) -> Option<u64> {
    (duration_ms > 0).then(|| duration_ms / 60_000 + u64::from(duration_ms % 60_000 >= 30_000))
}

// reuse-ignore: a candidate without a cover gets no handle; insert_candidate_picture only registers one.
fn candidate_picture_url(
    handles: &ThumbnailHandleRegistry,
    window_label: &str,
    session_id: &str,
    account: AccountScope,
    picture: CandidatePictureHandle,
    has_cover: bool,
) -> Option<String> {
    if !has_cover {
        return None;
    }
    handles
        .insert_candidate_picture(
            window_label,
            session_id,
            account,
            picture,
            ThumbnailCancelToken::default(),
        )
        .map(|handle| thumb_handle_url(&handle))
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_cancel<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeCancelInput,
) -> Result<(), IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    timed_command(
        &state,
        SCRAPE_CANCEL_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            let mut slot = mypikpak_core::sync::lock(&state.preview_job);
            svc.cancel(s, &input.job_id);
            if slot
                .as_ref()
                .is_some_and(|(session, _, job)| session == s && job == &input.job_id)
            {
                *slot = None;
            }
            Ok(())
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> CandidatePictureHandle {
        CandidatePictureHandle {
            job_id: "job".into(),
            folder_id: "folder".into(),
            candidate_id: "candidate".into(),
        }
    }

    #[test]
    fn lc84_r6_a_candidate_without_cover_has_no_handle() {
        let handles = ThumbnailHandleRegistry::default();
        assert_eq!(
            candidate_picture_url(
                &handles,
                "workspace",
                "session",
                "account".into(),
                picture(),
                false,
            ),
            None
        );
    }

    #[test]
    fn lc84_r6_candidate_picture_handles_are_stable() {
        let handles = ThumbnailHandleRegistry::default();
        let first = candidate_picture_url(
            &handles,
            "workspace",
            "session",
            "account".into(),
            picture(),
            true,
        )
        .unwrap();
        let again = candidate_picture_url(
            &handles,
            "workspace",
            "session",
            "account".into(),
            picture(),
            true,
        )
        .unwrap();
        assert_eq!(first, again);
    }

    #[test]
    fn lc84_r6_length_of_the_main_video_in_minutes() {
        assert_eq!(rounded_minutes(1_500_000), Some(25));
        assert_eq!(rounded_minutes(1_530_000), Some(26));
        assert_eq!(rounded_minutes(7_200_000), Some(120));
    }

    #[test]
    fn lc84_r6_no_length_is_null() {
        assert_eq!(rounded_minutes(0), None);
        assert_eq!(
            serde_json::to_value(LibraryWorkLengthDto {
                minutes: rounded_minutes(0),
            })
            .unwrap(),
            serde_json::json!({ "minutes": null })
        );
    }
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_commit<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeCommitInput,
) -> Result<LibraryCommitDto, IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    let ports = writes(window, &state)?;
    timed_command(
        &state,
        SCRAPE_COMMIT_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            let op_ids = svc
                .commit(
                    s,
                    &input.job_id,
                    &input.folder_ids,
                    input.overwrite_cover,
                    input.with_subtitles,
                    &ports,
                )
                .await?;
            Ok(LibraryCommitDto { op_ids })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_subtitle_enqueue<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySubtitleEnqueueInput,
) -> Result<(), IpcError> {
    let session = input.expected_session_id.clone();
    let svc = service(&window, &state, &session)?;
    let folders = input.folder_ids;
    timed_command(
        &state,
        SUBTITLE_ENQUEUE_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move { run_blocking(move || svc.subtitle_enqueue(&session, &folders)).await },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_subtitle_status<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySubtitleStatusInput,
) -> Result<Vec<LibrarySubtitleStatusDto>, IpcError> {
    let session = input.expected_session_id.clone();
    let svc = service(&window, &state, &session)?;
    let folders = input.folder_ids;
    let jobs = run_blocking(move || svc.subtitle_status(&session, &folders))
        .await
        .map_err(IpcError::from)?;
    Ok(jobs.into_iter().map(Into::into).collect())
}

#[tauri::command]
#[specta::specta]
pub async fn library_write_ops_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<Vec<LibraryWriteOpDto>, IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    run_blocking(move || {
        svc.write_ops_list(&input.expected_session_id)
            .map(|ops| ops.into_iter().map(Into::into).collect())
    })
    .await
    .map_err(Into::into)
}

#[tauri::command]
#[specta::specta]
pub async fn library_write_retry<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryWriteOpInput,
) -> Result<(), IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    let ports = writes(window, &state)?;
    timed_command(
        &state,
        WRITE_RETRY_OPERATION,
        |error: DomainError| IpcError::from(error),
        async { svc.write_retry(s, &input.op_id, &ports).await },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_write_discard<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryWriteOpInput,
) -> Result<(), IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    let ports = writes(window, &state)?;
    timed_command(
        &state,
        WRITE_DISCARD_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            svc.write_discard(s, &input.op_id, ports.cloud.as_ref())
                .await
        },
    )
    .await
}

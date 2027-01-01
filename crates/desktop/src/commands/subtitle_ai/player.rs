//! Player-window commands of the AI subtitles. Viewer scope, the session key
//! and `expectedSessionId` as the other player commands.

use mypikpak_core::playback::subtitle_ai::{
    RunSnapshot, RunState, StartOutcome, StartRequest, choose_run_of_entry,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use mypikpak_core::{
    playback::PlaybackService, settings::SettingsService, transfers::ports::Clock,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, SessionKey},
};
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use super::{
    dto::{
        SubtitleAiDownloadInputDto, SubtitleAiFolderDto, SubtitleAiPickedFileDto,
        SubtitleAiSessionInputDto, SubtitleAiStartInputDto, SubtitleAiStateDto,
    },
    film::start_from_session,
    state::page_state,
    subscribe::{Pace, pace, wait_ms},
};
use crate::{
    ipc::{
        command::{WindowScope, require_scope, timed_command},
        error::IpcError,
    },
    wiring::AppState,
};

// reuse-ignore: wraps the shared session_key of the player DTOs
fn session_key(playback_id: String, window_id: String, generation: u64) -> SessionKey {
    crate::ipc::dto::player::session_key(playback_id, window_id, generation)
}

/// Services the subscription reads after the command has returned.
#[derive(Clone)]
struct PageReader {
    playback: Arc<PlaybackService>,
    settings: Arc<SettingsService>,
    subtitle_ai: Arc<crate::wiring::subtitle_ai::SubtitleAiRuntime>,
    clock: Arc<dyn Clock>,
    /// The stored run of this subscription and entry, read once.
    stored: Arc<Mutex<HashMap<EntryId, Option<RunSnapshot>>>>,
}

impl PageReader {
    // reuse-ignore: copies the Arcs the subscription needs after the command returns
    fn from_state(state: &AppState) -> Self {
        Self {
            playback: state.playback.clone(),
            settings: state.settings.clone(),
            subtitle_ai: state.subtitle_ai.clone(),
            clock: state.clock.clone(),
            stored: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

fn require_viewer<R: Runtime>(
    window: &WebviewWindow<R>,
    window_id: &str,
    operation: &'static str,
) -> Result<(), IpcError> {
    require_scope(
        window,
        WindowScope::MatchingViewer {
            window_id,
            operation,
        },
    )
}

/// The one state of the open film.
// reuse-ignore: page state of the AI subtitle panel; PlaybackService::current_state is the player session
async fn read_page_state(
    reader: &PageReader,
    window_id: &str,
    expected_session_id: &str,
) -> Result<(SubtitleAiStateDto, EntryId), DomainError> {
    let boot = reader.playback.bootstrap(window_id)?;
    if boot.expected_session_id != expected_session_id {
        return Err(DomainError::SessionChanged);
    }
    reader
        .playback
        .verify_session_active(&boot.opened.key, expected_session_id)?;
    let index = usize::try_from(boot.opened.film.index).unwrap_or(0);
    let entry = boot
        .opened
        .film
        .items
        .get(index)
        .map(|film| film.entry_id.clone())
        .ok_or(DomainError::InvalidInput)?;
    let live = choose_run_of_entry(&reader.subtitle_ai.service.watch().borrow(), &entry);
    let run = match live {
        Some(run) => Some(run),
        None => stored_once(reader, expected_session_id, &entry).await?,
    };
    let low_battery = reader.subtitle_ai.low_battery.borrow().as_deref() == Some(entry.0.as_str());
    let target = reader
        .settings
        .subtitle_ai_target(expected_session_id)
        .await
        .unwrap_or_else(|_| "zh".to_owned());
    let parts = reader.subtitle_ai.store.watch().borrow().clone();
    let space = reader.subtitle_ai.store.space(None).await.unwrap_or(
        mypikpak_core::playback::subtitle_ai::ports::PartSpace {
            free_bytes: 0,
            needed_bytes: 0,
        },
    );
    let folder = reader.subtitle_ai.store.folder_path();
    let card = reader.subtitle_ai.store.card();
    Ok((
        page_state(
            run.as_ref(),
            &parts,
            space,
            card,
            &target,
            &folder,
            low_battery,
        ),
        entry,
    ))
}

async fn stored_once(
    reader: &PageReader,
    expected_session_id: &str,
    entry: &EntryId,
) -> Result<Option<RunSnapshot>, DomainError> {
    if let Some(run) = mypikpak_core::sync::lock(&reader.stored).get(entry) {
        return Ok(run.clone());
    }
    let run = reader
        .subtitle_ai
        .service
        .stored_of_entry(expected_session_id, entry)
        .await?;
    mypikpak_core::sync::lock(&reader.stored).insert(entry.clone(), run.clone());
    Ok(run)
}

/// SAI-R2: a download that carries a start claims that run first, as start does.
async fn download_pressed(
    state: &AppState,
    key: &SessionKey,
    expected_session_id: &str,
    folder_grant: Option<String>,
    start: Option<StartRequest>,
) -> Result<(), DomainError> {
    if let Some(request) = &start {
        claim_coming_run(state, key, expected_session_id, request).await?;
    }
    state
        .subtitle_ai
        .service
        .download_then_start(expected_session_id, folder_grant, start)
}

/// SAI-R7: the press claims the coming run, for start and for a download that
/// starts one.
async fn claim_coming_run(
    state: &AppState,
    key: &SessionKey,
    expected_session_id: &str,
    request: &StartRequest,
) -> Result<(), DomainError> {
    let account = state.session.committed_account(expected_session_id)?;
    let run_key = mypikpak_core::playback::subtitle_ai::RunKey {
        account,
        entry: request.entry.clone(),
        target: request.target.clone(),
    };
    state
        .subtitle_ai
        .view
        .claim(key, expected_session_id, run_key)
        .await?;
    state
        .settings
        .remember_subtitle_ai_target(expected_session_id, request.target.as_str())
        .await
}

async fn opened_film(
    state: &AppState,
    key: &SessionKey,
    expected_session_id: &str,
) -> Result<mypikpak_core::playback::ports::OpenedPlayback, DomainError> {
    state
        .playback
        .verify_session_active(key, expected_session_id)?;
    let boot = state.playback.bootstrap(&key.window_label.0)?;
    if boot.expected_session_id != expected_session_id || boot.opened.key != *key {
        return Err(DomainError::StaleSession);
    }
    Ok(boot.opened)
}

#[tauri::command]
#[specta::specta]
pub async fn subtitle_ai_subscribe<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SubtitleAiSessionInputDto,
    on_state: Channel<SubtitleAiStateDto>,
) -> Result<(), IpcError> {
    const OPERATION: &str = "subtitle_ai_subscribe";
    require_viewer(&window, &input.window_id, OPERATION)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async move {
            let key = session_key(
                input.playback_id.clone(),
                input.window_id.clone(),
                input.generation,
            );
            state_ref
                .playback
                .verify_session_active(&key, &input.expected_session_id)?;
            let reader = PageReader::from_state(state_ref);
            let mut runs = reader.subtitle_ai.service.watch();
            let mut parts = reader.subtitle_ai.store.watch();
            let mut battery = reader.subtitle_ai.low_battery.subscribe();
            let (first, _) =
                read_page_state(&reader, &input.window_id, &input.expected_session_id).await?;
            if on_state.send(first).is_err() {
                return Ok(());
            }
            let window_id = input.window_id.clone();
            let expected = input.expected_session_id.clone();
            let generation = state_ref.streams.next_generation();
            let label = window.label().to_owned();
            state_ref.streams.replace(
                &label,
                crate::wiring::StreamKind::SubtitleAi,
                generation,
                async move {
                    let mut last_sent = reader.clock.now_ms();
                    let mut held = false;
                    loop {
                        if held {
                            mypikpak_core::retry::sleep_ms(wait_ms(
                                last_sent,
                                reader.clock.now_ms(),
                            ))
                            .await;
                        } else {
                            let changed = tokio::select! {
                                result = runs.changed() => result.is_ok(),
                                result = parts.changed() => result.is_ok(),
                                result = battery.changed() => result.is_ok(),
                            };
                            if !changed {
                                break;
                            }
                        }
                        let now = reader.clock.now_ms();
                        match pace(Some(last_sent), now) {
                            Pace::Hold => held = true,
                            Pace::Send => {
                                let Ok((next, _)) =
                                    read_page_state(&reader, &window_id, &expected).await
                                else {
                                    break;
                                };
                                if on_state.send(next).is_err() {
                                    break;
                                }
                                last_sent = now;
                                held = false;
                            }
                        }
                    }
                    if held
                        && let Ok((next, _)) = read_page_state(&reader, &window_id, &expected).await
                    {
                        let _ = on_state.send(next);
                    }
                },
            );
            Ok(())
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn subtitle_ai_start<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SubtitleAiStartInputDto,
) -> Result<(), IpcError> {
    const OPERATION: &str = "subtitle_ai_start";
    require_viewer(&window, &input.window_id, OPERATION)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async move {
            let key = session_key(
                input.playback_id.clone(),
                input.window_id.clone(),
                input.generation,
            );
            let opened = opened_film(state_ref, &key, &input.expected_session_id).await?;
            let request = start_from_session(
                &opened,
                &key,
                input.source_lang.as_deref(),
                &input.target_lang,
                input.ignore_battery,
            )?;
            claim_coming_run(state_ref, &key, &input.expected_session_id, &request).await?;
            let entry = request.entry.0.clone();
            match state_ref
                .subtitle_ai
                .service
                .start(&input.expected_session_id, request)
                .await?
            {
                StartOutcome::Started(_) | StartOutcome::PartsMissing => {
                    state_ref.subtitle_ai.low_battery.send_replace(None);
                }
                StartOutcome::LowBattery => {
                    state_ref.subtitle_ai.low_battery.send_replace(Some(entry));
                }
            }
            Ok(())
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn subtitle_ai_stop<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SubtitleAiSessionInputDto,
) -> Result<(), IpcError> {
    const OPERATION: &str = "subtitle_ai_stop";
    require_viewer(&window, &input.window_id, OPERATION)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async move {
            let key = session_key(
                input.playback_id.clone(),
                input.window_id.clone(),
                input.generation,
            );
            let opened = opened_film(state_ref, &key, &input.expected_session_id).await?;
            let index = usize::try_from(opened.film.index).unwrap_or(0);
            if let Some(film) = opened.film.items.get(index)
                && let Some(run) = state_ref.subtitle_ai.service.run_of_entry(&film.entry_id)
            {
                state_ref.subtitle_ai.service.stop(&run.request_id);
            }
            state_ref.subtitle_ai.low_battery.send_replace(None);
            Ok(())
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn subtitle_ai_retry<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SubtitleAiSessionInputDto,
) -> Result<(), IpcError> {
    const OPERATION: &str = "subtitle_ai_retry";
    require_viewer(&window, &input.window_id, OPERATION)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async move {
            let key = session_key(
                input.playback_id.clone(),
                input.window_id.clone(),
                input.generation,
            );
            let opened = opened_film(state_ref, &key, &input.expected_session_id).await?;
            let index = usize::try_from(opened.film.index).unwrap_or(0);
            let film = opened
                .film
                .items
                .get(index)
                .ok_or(DomainError::InvalidInput)?;
            let run_id = match state_ref
                .subtitle_ai
                .service
                .run_of_entry(&film.entry_id)
                .filter(|run| run.state == RunState::UploadFailed)
            {
                Some(run) => run.request_id,
                None => state_ref
                    .subtitle_ai
                    .service
                    .stored_of_entry(&input.expected_session_id, &film.entry_id)
                    .await?
                    .filter(|run| run.state == RunState::UploadFailed)
                    .map(|run| run.request_id)
                    .ok_or(DomainError::OperationNotFound)?,
            };
            state_ref
                .subtitle_ai
                .service
                .retry_upload(&input.expected_session_id, &run_id)
                .await?;
            Ok(())
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn subtitle_ai_download<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SubtitleAiDownloadInputDto,
) -> Result<(), IpcError> {
    const OPERATION: &str = "subtitle_ai_download";
    require_viewer(&window, &input.window_id, OPERATION)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async move {
            let key = session_key(
                input.playback_id.clone(),
                input.window_id.clone(),
                input.generation,
            );
            let opened = opened_film(state_ref, &key, &input.expected_session_id).await?;
            let start = match &input.then_start {
                Some(then) => Some(start_from_session(
                    &opened,
                    &key,
                    then.source_lang.as_deref(),
                    &then.target_lang,
                    then.ignore_battery,
                )?),
                None => None,
            };
            download_pressed(
                state_ref,
                &key,
                &input.expected_session_id,
                input.folder_grant.clone(),
                start,
            )
            .await?;
            Ok(())
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn subtitle_ai_download_cancel<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SubtitleAiSessionInputDto,
) -> Result<(), IpcError> {
    const OPERATION: &str = "subtitle_ai_download_cancel";
    require_viewer(&window, &input.window_id, OPERATION)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async move {
            let key = session_key(
                input.playback_id.clone(),
                input.window_id.clone(),
                input.generation,
            );
            opened_film(state_ref, &key, &input.expected_session_id).await?;
            state_ref.subtitle_ai.service.cancel_download();
            Ok(())
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn subtitle_ai_pick_file<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SubtitleAiSessionInputDto,
) -> Result<SubtitleAiPickedFileDto, IpcError> {
    const OPERATION: &str = "subtitle_ai_pick_file";
    require_viewer(&window, &input.window_id, OPERATION)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async move {
            let key = session_key(
                input.playback_id.clone(),
                input.window_id.clone(),
                input.generation,
            );
            opened_film(state_ref, &key, &input.expected_session_id).await?;
            let Some(grant) = state_ref.subtitle_ai.grants.pick_file(&window).await? else {
                return Ok(SubtitleAiPickedFileDto { picked: false });
            };
            let part = state_ref.subtitle_ai.store.identify_picked(&grant).await?;
            let Some(part) = part else {
                state_ref.subtitle_ai.grants.revoke(&grant);
                return Err(DomainError::InvalidInput);
            };
            state_ref.subtitle_ai.store.use_picked(part, &grant).await?;
            Ok(SubtitleAiPickedFileDto { picked: true })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn subtitle_ai_pick_folder<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SubtitleAiSessionInputDto,
) -> Result<Option<SubtitleAiFolderDto>, IpcError> {
    const OPERATION: &str = "subtitle_ai_pick_folder";
    require_viewer(&window, &input.window_id, OPERATION)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async move {
            let key = session_key(
                input.playback_id.clone(),
                input.window_id.clone(),
                input.generation,
            );
            opened_film(state_ref, &key, &input.expected_session_id).await?;
            let Some(grant) = state_ref
                .subtitle_ai
                .grants
                .pick_folder(state_ref.picker.as_ref())
                .await?
            else {
                return Ok(None);
            };
            let folder = state_ref.subtitle_ai.grants.folder_label(&grant)?;
            let space = state_ref.subtitle_ai.store.space(Some(&grant)).await?;
            Ok(Some(SubtitleAiFolderDto {
                folder_grant: grant,
                folder,
                free_bytes: space.free_bytes,
            }))
        },
    )
    .await
}

#[cfg(test)]
#[cfg(any(debug_assertions, feature = "dev-fake"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::wiring::subtitle_ai::doubles_tests::{life_ready, signed_in_state};
    use mypikpak_core::playback::subtitle_ai::{
        LanguageCode, Progress, RunKey, RunSnapshot, RunState, choose_run_of_entry,
        ports::SubtitleView,
    };
    use mypikpak_domain::playback::EntryId;

    fn snapshot(entry: &str, target: &str, state: RunState, id: &str) -> RunSnapshot {
        RunSnapshot {
            request_id: id.into(),
            key: RunKey {
                account: "acc".into(),
                entry: EntryId(entry.into()),
                target: LanguageCode::parse(target).unwrap(),
            },
            source: None,
            state,
            progress: Progress { done: 0, total: 1 },
            line_count: 0,
            file_name: None,
        }
    }

    #[test]
    fn sai_ipc_the_working_run_of_a_video_comes_before_an_ended_one() {
        let ended = snapshot("v1", "zh", RunState::Stopped, "ended");
        let working = snapshot("v1", "en", RunState::Listening, "working");
        let chosen = choose_run_of_entry(&[ended, working], &EntryId("v1".into())).unwrap();
        assert_eq!(chosen.request_id, "working");
        let later = snapshot("v1", "ja", RunState::Done, "later");
        let earlier = snapshot("v1", "zh", RunState::Stopped, "earlier");
        let chosen = choose_run_of_entry(&[later, earlier], &EntryId("v1".into())).unwrap();
        assert_eq!(chosen.request_id, "later");
    }

    #[tokio::test]
    async fn sai_r7_a_download_that_starts_a_run_claims_its_place() {
        let (state, session) = signed_in_state().await;
        let opened = state
            .playback
            .open(&session, "viewer", EntryId("v1".into()))
            .await
            .unwrap();
        let request = start_from_session(&opened, &opened.key, None, "zh", true).unwrap();
        download_pressed(&state, &opened.key, &session, None, Some(request))
            .await
            .unwrap();
        let run_key = RunKey {
            account: state.session.committed_account(&session).unwrap(),
            entry: EntryId("v1".into()),
            target: LanguageCode::parse("zh").unwrap(),
        };
        state
            .subtitle_ai
            .view
            .show(&run_key, "1\n00:00:00,000 --> 00:00:01,000\nline\n")
            .await
            .unwrap();
        assert!(
            state
                .playback
                .bootstrap("viewer")
                .unwrap()
                .opened
                .state
                .subtitle_track
                .is_some()
        );

        let (plain, plain_session) = signed_in_state().await;
        let opened = plain
            .playback
            .open(&plain_session, "viewer", EntryId("v1".into()))
            .await
            .unwrap();
        download_pressed(&plain, &opened.key, &plain_session, None, None)
            .await
            .unwrap();
        assert!(
            !plain
                .subtitle_ai
                .view
                .holds_session(&opened.key.playback_id)
        );
        let plain_key = RunKey {
            account: plain.session.committed_account(&plain_session).unwrap(),
            entry: EntryId("v1".into()),
            target: LanguageCode::parse("zh").unwrap(),
        };
        plain
            .subtitle_ai
            .view
            .show(&plain_key, "1\n00:00:00,000 --> 00:00:01,000\nline\n")
            .await
            .unwrap();
        assert!(
            plain
                .playback
                .bootstrap("viewer")
                .unwrap()
                .opened
                .state
                .subtitle_track
                .is_none()
        );
    }

    #[tokio::test]
    async fn sai_ipc_a_message_reads_neither_card_nor_database_again() {
        #[cfg(windows)]
        crate::wiring::subtitle_ai::doubles_tests::assert_card_probed_once().await;

        let (state, session, doubles) = life_ready().await;
        state
            .playback
            .open(&session, "viewer", EntryId("v1".into()))
            .await
            .unwrap();
        let reader = PageReader::from_state(&state);
        read_page_state(&reader, "viewer", &session).await.unwrap();
        let reads = doubles.run_reads.load(std::sync::atomic::Ordering::SeqCst);
        read_page_state(&reader, "viewer", &session).await.unwrap();
        assert_eq!(
            doubles.run_reads.load(std::sync::atomic::Ordering::SeqCst),
            reads
        );
    }
}

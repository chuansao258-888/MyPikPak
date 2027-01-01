//! Workspace commands of the AI subtitles: stop a run from a notice, and the
//! settings row of the parts.

use tauri::{Runtime, State, WebviewWindow};

use super::dto::{SubtitleAiRunStopInputDto, SubtitleAiSessionOnlyInputDto, SubtitleAiStorageDto};
use crate::{
    ipc::{
        command::{WindowScope, require_scope, timed_command},
        error::IpcError,
    },
    wiring::AppState,
};

// reuse-ignore: workspace session fence of these three commands
fn require_session(
    state: &AppState,
    expected_session_id: &str,
) -> Result<(), mypikpak_domain::error::DomainError> {
    state
        .session
        .committed_account(expected_session_id)
        .map(|_| ())
}

/// SAI-R12: the notice stops the run it names.
pub fn stop_named_run(state: &AppState, run_id: &str) {
    state.subtitle_ai.service.stop(run_id);
}

/// SAI-R13: ends the run and the engines, then deletes only the own files.
pub async fn delete_parts(state: &AppState) -> Result<(), mypikpak_domain::error::DomainError> {
    state.subtitle_ai.service.halt_for_delete().await;
    state.subtitle_ai.store.delete_downloaded().await
}

/// SAI-R13: bytes of the files the app wrote.
pub fn own_installed_bytes(state: &AppState) -> u64 {
    state.subtitle_ai.store.installed_bytes()
}

#[tauri::command]
#[specta::specta]
pub async fn subtitle_ai_run_stop<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SubtitleAiRunStopInputDto,
) -> Result<(), IpcError> {
    const OPERATION: &str = "subtitle_ai_run_stop";
    require_scope(&window, WindowScope::Workspace)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async move {
            require_session(state_ref, &input.expected_session_id)?;
            stop_named_run(state_ref, &input.run_id);
            Ok(())
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
// reuse-ignore: IPC command of the settings row; SubtitleAiParts is the assembly input
pub async fn subtitle_ai_parts<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SubtitleAiSessionOnlyInputDto,
) -> Result<SubtitleAiStorageDto, IpcError> {
    const OPERATION: &str = "subtitle_ai_parts";
    require_scope(&window, WindowScope::Workspace)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async move {
            require_session(state_ref, &input.expected_session_id)?;
            Ok(SubtitleAiStorageDto {
                installed_bytes: own_installed_bytes(state_ref),
                folder: state_ref.subtitle_ai.store.folder_path(),
                busy: state_ref.subtitle_ai.service.busy()
                    || state_ref
                        .subtitle_ai
                        .store
                        .watch()
                        .borrow()
                        .iter()
                        .any(|part| {
                            matches!(
                                part.state,
                                mypikpak_core::playback::subtitle_ai::PartState::Downloading(_)
                            )
                        }),
            })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn subtitle_ai_parts_delete<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SubtitleAiSessionOnlyInputDto,
) -> Result<(), IpcError> {
    const OPERATION: &str = "subtitle_ai_parts_delete";
    require_scope(&window, WindowScope::Workspace)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async move {
            require_session(state_ref, &input.expected_session_id)?;
            delete_parts(state_ref).await
        },
    )
    .await
}

#[cfg(test)]
#[cfg(any(debug_assertions, feature = "dev-fake"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::wiring::subtitle_ai::doubles_tests::{life_ready, start_held_film};
    use mypikpak_core::playback::subtitle_ai::RunState;

    #[tokio::test]
    async fn sai_r13_delete_ends_a_run_first() {
        let (state, session, doubles) = life_ready().await;
        start_held_film(&state, &session, &doubles, true).await;
        delete_parts(&state).await.unwrap();
        let events = doubles.events.borrow().clone();
        let release = events.iter().position(|event| *event == "release").unwrap();
        let delete = events.iter().position(|event| *event == "delete").unwrap();
        assert!(release < delete, "{events:?}");
        assert!(
            state
                .subtitle_ai
                .service
                .watch()
                .borrow()
                .iter()
                .all(|run| run.state == RunState::Stopped)
        );
        assert!(!state.subtitle_ai.service.busy());
    }
}

use mypikpak_domain::duplicates::KeepRule;
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, run_blocking, timed_command},
        dto::{
            DuplicateVerificationDto, DuplicatesCancelInputDto, DuplicatesFindDto,
            DuplicatesFindInputDto, DuplicatesVerifyInputDto,
            duplicates::{
                DuplicatesKeepRulesGetInputDto, DuplicatesKeepRulesSetInputDto, KeepRuleDto,
            },
        },
        error::{IpcError, SearchContext},
    },
    wiring::AppState,
};

const FIND_OPERATION: &str = "duplicates_find";
const CANCEL_OPERATION: &str = "duplicates_cancel";
const VERIFY_OPERATION: &str = "duplicates_verify";
const KEEP_RULES_GET_OPERATION: &str = "duplicates_keep_rules_get";
const KEEP_RULES_SET_OPERATION: &str = "duplicates_keep_rules_set";

#[tauri::command]
#[specta::specta]
pub async fn duplicates_find<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DuplicatesFindInputDto,
) -> Result<DuplicatesFindDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let mapping = |error| IpcError::search(error, SearchContext::Initial, FIND_OPERATION);
    let state_ref: &AppState = &state;
    timed_command(&state, FIND_OPERATION, mapping, async move {
        let service = state_ref
            .duplicates
            .clone()
            .ok_or(mypikpak_domain::error::DomainError::UnsupportedCapability)?;
        run_blocking(move || {
            let expected = input.expected_session_id.clone();
            let search_id = input.search_id.clone();
            service
                .find(&expected, &search_id, &input.into())
                .and_then(DuplicatesFindDto::try_from)
        })
        .await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn duplicates_cancel<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DuplicatesCancelInputDto,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let mapping = |error| IpcError::search(error, SearchContext::Initial, CANCEL_OPERATION);
    let state_ref: &AppState = &state;
    timed_command(&state, CANCEL_OPERATION, mapping, async move {
        let service = state_ref
            .duplicates
            .as_ref()
            .ok_or(mypikpak_domain::error::DomainError::UnsupportedCapability)?;
        service.cancel(&input.expected_session_id, &input.search_id)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn duplicates_verify<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DuplicatesVerifyInputDto,
) -> Result<Vec<DuplicateVerificationDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let mapping = |error| IpcError::search(error, SearchContext::Initial, VERIFY_OPERATION);
    let state_ref: &AppState = &state;
    timed_command(&state, VERIFY_OPERATION, mapping, async move {
        let service = state_ref
            .duplicates
            .clone()
            .ok_or(mypikpak_domain::error::DomainError::UnsupportedCapability)?;
        service
            .verify(
                &input.expected_session_id,
                input
                    .entry_ids
                    .into_iter()
                    .map(mypikpak_domain::drive::EntryId)
                    .collect(),
            )
            .await
            .and_then(|rows| {
                rows.into_iter()
                    .map(DuplicateVerificationDto::try_from)
                    .collect()
            })
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn duplicates_keep_rules_get<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DuplicatesKeepRulesGetInputDto,
) -> Result<Vec<KeepRuleDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let mapping = |error| IpcError::search(error, SearchContext::Initial, KEEP_RULES_GET_OPERATION);
    let state_ref: &AppState = &state;
    timed_command(&state, KEEP_RULES_GET_OPERATION, mapping, async move {
        let service = state_ref
            .duplicates
            .clone()
            .ok_or(mypikpak_domain::error::DomainError::UnsupportedCapability)?;
        run_blocking(move || {
            service
                .keep_rules(&input.expected_session_id)
                .map(|rules| rules.into_iter().map(KeepRuleDto::from).collect())
        })
        .await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn duplicates_keep_rules_set<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DuplicatesKeepRulesSetInputDto,
) -> Result<Vec<KeepRuleDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let mapping = |error| IpcError::search(error, SearchContext::Initial, KEEP_RULES_SET_OPERATION);
    let state_ref: &AppState = &state;
    timed_command(&state, KEEP_RULES_SET_OPERATION, mapping, async move {
        let service = state_ref
            .duplicates
            .clone()
            .ok_or(mypikpak_domain::error::DomainError::UnsupportedCapability)?;
        service
            .set_keep_rules(
                &input.expected_session_id,
                input.rules.into_iter().map(KeepRule::from).collect(),
            )
            .await
            .map(|rules| rules.into_iter().map(KeepRuleDto::from).collect())
    })
    .await
}

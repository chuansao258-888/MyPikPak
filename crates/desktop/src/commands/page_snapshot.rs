//! STU-B04/STU-B06: best-effort persisted first-page snapshots shared by the
//! network-only pages. Missing or failed snapshots never block the page: the
//! caller falls back to the normal server read.

use crate::wiring::AppState;

pub(crate) async fn load_page_snapshot(
    state: &AppState,
    expected_session_id: &str,
    key: &str,
) -> Option<String> {
    let store = state.page_snapshots.clone()?;
    let account = state.session.committed_account(expected_session_id).ok()?;
    let key = key.to_owned();
    tokio::task::spawn_blocking(move || store.load(&account, &key).ok().flatten())
        .await
        .ok()
        .flatten()
}

pub(crate) async fn save_page_snapshot(
    state: &AppState,
    expected_session_id: &str,
    key: &str,
    payload: String,
) {
    let Some(store) = state.page_snapshots.clone() else {
        return;
    };
    let Ok(account) = state.session.committed_account(expected_session_id) else {
        return;
    };
    let key = key.to_owned();
    let _ = tokio::task::spawn_blocking(move || store.save(&account, &key, &payload)).await;
}

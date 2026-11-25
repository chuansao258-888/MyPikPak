mod playback_common;

use mypikpak_domain::playback::HistoryWriteVerdict;
use mypikpak_domain::{
    error::DomainError,
    playback::{HistoryClearScope, HistoryFilter, HistoryStatus, MediaCategory, ProgressReason},
};
use playback_common::*;

#[tokio::test]
async fn list_filters_and_is_account_scoped() {
    let harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 1_000));
    harness.store.seed("account-a", unavailable_row("entry-u"));
    harness
        .store
        .seed("account-b", resumable_row("entry-a", 2_000));
    let all = harness
        .history
        .list(&harness.session_id, HistoryFilter::All)
        .expect("list");
    assert_eq!(all.len(), 2, "only the committed account is listed");
    let resumable = harness
        .history
        .list(&harness.session_id, HistoryFilter::Resumable)
        .expect("list");
    assert_eq!(resumable.len(), 1);
    assert_eq!(resumable[0].entry_id.0, "entry-a");
    let unavailable = harness
        .history
        .list(&harness.session_id, HistoryFilter::Unavailable)
        .expect("list");
    assert_eq!(unavailable.len(), 1);
    assert_eq!(unavailable[0].entry_id.0, "entry-u");
}

#[tokio::test]
async fn list_after_session_change_is_session_changed() {
    let mut harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 1_000));
    assert!(
        harness
            .history
            .list(&harness.session_id, HistoryFilter::All)
            .is_ok()
    );
    let stale_session = harness.session_id.clone();
    let new_session = harness.switch_account("account-b").await;
    assert_eq!(
        harness.history.list(&stale_session, HistoryFilter::All),
        Err(DomainError::SessionChanged)
    );
    // The fresh login sees the new account instead, not the old rows.
    let fresh = harness
        .history
        .list(&new_session, HistoryFilter::All)
        .expect("new session lists");
    assert!(fresh.is_empty());
}

#[tokio::test]
async fn late_progress_after_account_switch_is_stale_session() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    // Composition-root close path (M8A-14), then the late progress arrives.
    with_timeout("close_account", harness.service.close_account("account-a")).await;
    let video = entry("v1", MediaCategory::Video, Some("root"));
    assert_eq!(
        harness
            .history
            .record_progress(&opened.key, &video, 5_000, 60_000, ProgressReason::Tick),
        Ok(HistoryWriteVerdict::StaleSession)
    );
}

#[tokio::test]
async fn mark_unavailable_then_available_round_trip() {
    let harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 1_000));
    harness
        .history
        .mark_unavailable(&harness.session_id, "entry-a")
        .expect("mark");
    assert_eq!(
        harness
            .store
            .row("account-a", "entry-a")
            .expect("row kept")
            .status,
        HistoryStatus::Unavailable
    );
    harness
        .history
        .mark_available(&harness.session_id, "entry-a")
        .expect("mark back");
    assert_eq!(
        harness.store.row("account-a", "entry-a").unwrap().status,
        HistoryStatus::Resumable
    );
    // Unknown sessions cannot address the store at all (M8-R21).
    assert_eq!(
        harness.history.mark_unavailable("ghost-session", "entry-a"),
        Err(DomainError::SessionChanged)
    );
}

#[tokio::test]
async fn empty_session_id_is_invalid_input() {
    let harness = Harness::new().await;
    assert_eq!(
        harness.history.list("", HistoryFilter::All),
        Err(DomainError::InvalidInput)
    );
    assert_eq!(
        harness
            .history
            .issue_clear_token("", HistoryClearScope::All),
        Err(DomainError::InvalidInput)
    );
    let token = mypikpak_domain::playback::HistoryClearToken::new("t".into());
    assert_eq!(
        harness.history.clear("", HistoryClearScope::All, &token),
        Err(DomainError::InvalidInput)
    );
    assert_eq!(
        harness.history.mark_unavailable("", "entry-a"),
        Err(DomainError::InvalidInput)
    );
}

fn unavailable_row(entry_id: &str) -> mypikpak_domain::playback::HistoryEntry {
    mypikpak_domain::playback::HistoryEntry {
        entry_id: mypikpak_domain::playback::EntryId(entry_id.into()),
        entry_name: format!("name-{entry_id}"),
        category: MediaCategory::Video,
        position_ms: 0,
        duration_ms: 0,
        status: HistoryStatus::Unavailable,
        updated_at: 1,
    }
}

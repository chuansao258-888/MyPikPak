mod playback_common;

use mypikpak_core::playback::{CLEAR_TOKEN_LIMIT, PROGRESS_FLUSH_MS};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, HistoryClearScope, HistoryClearToken, HistoryWriteVerdict, MediaCategory,
        PlaybackId, ProgressReason, SessionKey, WindowLabel,
    },
};
use playback_common::*;

fn key(tag: &str, generation: u64) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId(format!("p-{tag}-{generation}")),
        window_label: WindowLabel(format!("viewer-{tag}")),
        generation,
    }
}

fn issue(harness: &Harness, scope: HistoryClearScope) -> HistoryClearToken {
    harness
        .history
        .issue_clear_token(&harness.session_id, scope)
        .expect("issue")
        .0
}

#[tokio::test]
async fn clear_entry_scope_marks_only_sessions_of_that_entry_stale() {
    let harness = Harness::new().await;
    let video_a = entry("entry-a", MediaCategory::Video, None);
    let video_b = entry("entry-b", MediaCategory::Video, None);
    let key_a = key("entry", 1);
    let key_b = key("other", 1);
    harness
        .history
        .begin_session(key_a.clone(), "account-a", "entry-a")
        .unwrap();
    harness
        .history
        .begin_session(key_b.clone(), "account-a", "entry-b")
        .unwrap();
    harness
        .history
        .record_progress(&key_a, &video_a, 1_000, 60_000, ProgressReason::Pause)
        .unwrap();
    harness
        .history
        .record_progress(&key_b, &video_b, 2_000, 60_000, ProgressReason::Pause)
        .unwrap();
    let token = issue(
        &harness,
        HistoryClearScope::Entry(EntryId("entry-a".into())),
    );
    let (deleted, epoch) = harness
        .history
        .clear(
            &harness.session_id,
            HistoryClearScope::Entry(EntryId("entry-a".into())),
            &token,
        )
        .expect("clear");
    assert_eq!((deleted, epoch), (1, 1));
    // Late progress of the cleared entry's session is StaleSession (marked in memory)...
    assert_eq!(
        harness
            .history
            .record_progress(&key_a, &video_a, 5_000, 60_000, ProgressReason::Pause),
        Ok(HistoryWriteVerdict::StaleSession)
    );
    // ...while the other entry's session was not memory-marked: it reports the store's
    // StaleEpoch fence and its row survives the entry-scoped DELETE (M8A-23).
    assert_eq!(
        harness
            .history
            .record_progress(&key_b, &video_b, 8_000, 60_000, ProgressReason::Pause),
        Ok(HistoryWriteVerdict::StaleEpoch)
    );
    assert_eq!(
        harness
            .store
            .row("account-a", "entry-b")
            .unwrap()
            .position_ms,
        2_000
    );
    // A session opened after the clear takes the new epoch and writes again.
    let reopened = key("entry", 2);
    harness
        .history
        .begin_session(reopened.clone(), "account-a", "entry-b")
        .unwrap();
    assert_eq!(
        harness
            .history
            .record_progress(&reopened, &video_b, 8_000, 60_000, ProgressReason::Pause),
        Ok(HistoryWriteVerdict::Recorded)
    );
    assert_eq!(
        harness
            .store
            .row("account-a", "entry-b")
            .unwrap()
            .position_ms,
        8_000
    );
}

#[tokio::test]
async fn clear_all_scope_marks_every_session_of_the_account_stale() {
    let harness = Harness::new().await;
    let video_a = entry("entry-a", MediaCategory::Video, None);
    let video_b = entry("entry-b", MediaCategory::Video, None);
    let key_a = key("all", 1);
    let key_b = key("all", 2);
    harness
        .history
        .begin_session(key_a.clone(), "account-a", "entry-a")
        .unwrap();
    harness
        .history
        .begin_session(key_b.clone(), "account-a", "entry-b")
        .unwrap();
    harness
        .history
        .record_progress(&key_a, &video_a, 1_000, 60_000, ProgressReason::Pause)
        .unwrap();
    harness
        .history
        .record_progress(&key_b, &video_b, 2_000, 60_000, ProgressReason::Pause)
        .unwrap();
    let token = issue(&harness, HistoryClearScope::All);
    let (deleted, epoch) = harness
        .history
        .clear(&harness.session_id, HistoryClearScope::All, &token)
        .expect("clear");
    assert_eq!((deleted, epoch), (2, 1));
    assert!(harness.store.rows_for("account-a").is_empty());
    for (key, video) in [(&key_a, &video_a), (&key_b, &video_b)] {
        harness.clock.advance(PROGRESS_FLUSH_MS * 2);
        assert_eq!(
            harness
                .history
                .record_progress(key, video, 9_000, 60_000, ProgressReason::Pause),
            Ok(HistoryWriteVerdict::StaleSession),
            "cleared sessions must not resurrect rows"
        );
    }
    assert!(harness.store.rows_for("account-a").is_empty());
}

#[tokio::test]
async fn other_account_is_untouched_by_clear() {
    let harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 1_000));
    harness
        .store
        .seed("account-b", resumable_row("entry-a", 2_000));
    let token = issue(&harness, HistoryClearScope::All);
    let (deleted, _) = harness
        .history
        .clear(&harness.session_id, HistoryClearScope::All, &token)
        .expect("clear");
    assert_eq!(deleted, 1);
    assert!(harness.store.rows_for("account-a").is_empty());
    assert_eq!(harness.store.rows_for("account-b").len(), 1);
}

#[tokio::test]
async fn token_is_single_use() {
    let harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 1_000));
    harness
        .store
        .seed("account-a", resumable_row("entry-b", 2_000));
    let token = issue(
        &harness,
        HistoryClearScope::Entry(EntryId("entry-a".into())),
    );
    harness
        .history
        .clear(
            &harness.session_id,
            HistoryClearScope::Entry(EntryId("entry-a".into())),
            &token,
        )
        .expect("first clear");
    assert_eq!(
        harness.history.clear(
            &harness.session_id,
            HistoryClearScope::Entry(EntryId("entry-a".into())),
            &token
        ),
        Err(DomainError::ConfirmationInvalidated)
    );
    // The replay deleted nothing: the other row is still there.
    assert_eq!(harness.store.rows_for("account-a").len(), 1);
}

#[tokio::test]
async fn token_is_invalid_for_another_scope() {
    let harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 1_000));
    let token = issue(&harness, HistoryClearScope::All);
    assert_eq!(
        harness.history.clear(
            &harness.session_id,
            HistoryClearScope::Entry(EntryId("entry-a".into())),
            &token
        ),
        Err(DomainError::ConfirmationInvalidated)
    );
    assert_eq!(harness.store.rows_for("account-a").len(), 1);
}

#[tokio::test]
async fn token_is_invalid_for_another_session() {
    let mut harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 1_000));
    let token = issue(&harness, HistoryClearScope::All);
    // A second real login session cannot replay the first session's token.
    let other = harness.switch_account("account-b").await;
    assert_eq!(
        harness
            .history
            .clear(&other, HistoryClearScope::All, &token),
        Err(DomainError::ConfirmationInvalidated)
    );
    assert_eq!(harness.store.rows_for("account-a").len(), 1);
}

#[tokio::test]
async fn replayed_token_deletes_nothing() {
    let harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 1_000));
    let token = issue(
        &harness,
        HistoryClearScope::Entry(EntryId("entry-a".into())),
    );
    harness
        .history
        .clear(
            &harness.session_id,
            HistoryClearScope::Entry(EntryId("entry-a".into())),
            &token,
        )
        .expect("first clear");
    // Seed a fresh row for the same entry after the clear; the replay must not touch it.
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 3_000));
    assert_eq!(
        harness.history.clear(
            &harness.session_id,
            HistoryClearScope::Entry(EntryId("entry-a".into())),
            &token
        ),
        Err(DomainError::ConfirmationInvalidated)
    );
    assert_eq!(
        harness
            .store
            .row("account-a", "entry-a")
            .unwrap()
            .position_ms,
        3_000
    );
}

#[tokio::test]
async fn failed_clear_consumes_the_token_and_deletes_nothing() {
    let harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 1_000));
    let token = issue(&harness, HistoryClearScope::All);
    harness.store.set_fail_writes(true);
    assert_eq!(
        harness
            .history
            .clear(&harness.session_id, HistoryClearScope::All, &token),
        Err(DomainError::StorageFailed)
    );
    harness.store.set_fail_writes(false);
    assert_eq!(harness.store.rows_for("account-a").len(), 1);
    // Failure also consumes the token (issue registers, execution consumes once).
    assert_eq!(
        harness
            .history
            .clear(&harness.session_id, HistoryClearScope::All, &token),
        Err(DomainError::ConfirmationInvalidated)
    );
}

#[tokio::test]
async fn token_registry_evicts_the_oldest_after_64() {
    let harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 1_000));
    let mut oldest = None;
    let mut newest = None;
    for _ in 0..(CLEAR_TOKEN_LIMIT + 1) {
        let token = issue(&harness, HistoryClearScope::All);
        if oldest.is_none() {
            oldest = Some(token.clone());
        }
        newest = Some(token);
    }
    assert_eq!(
        harness.history.clear(
            &harness.session_id,
            HistoryClearScope::All,
            oldest.as_ref().expect("first token")
        ),
        Err(DomainError::ConfirmationInvalidated),
        "the oldest token must have been evicted"
    );
    assert!(
        harness
            .history
            .clear(
                &harness.session_id,
                HistoryClearScope::All,
                newest.as_ref().expect("last token")
            )
            .is_ok()
    );
}

#[tokio::test]
async fn token_debug_is_redacted_and_tokens_are_unpredictable_and_unique() {
    let harness = Harness::new().await;
    let (a, _) = harness
        .history
        .issue_clear_token(&harness.session_id, HistoryClearScope::All)
        .expect("issue a");
    let (b, _) = harness
        .history
        .issue_clear_token(&harness.session_id, HistoryClearScope::All)
        .expect("issue b");
    assert_ne!(a, b);
    for token in [&a, &b] {
        let shown = format!("{token:?}");
        assert!(
            !shown.contains(token.expose()),
            "Debug must not leak the token"
        );
        assert!(shown.contains("[REDACTED]"));
        // M8-R21: 32 random bytes as lowercase hex from the injected TokenSource.
        assert_eq!(token.expose().len(), 64);
        assert!(
            token
                .expose()
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
    }
}

#[tokio::test]
async fn affected_count_matches_scope() {
    let harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 1_000));
    harness
        .store
        .seed("account-a", resumable_row("entry-b", 2_000));
    harness
        .store
        .seed("account-b", resumable_row("entry-c", 3_000));
    assert_eq!(
        harness
            .history
            .issue_clear_token(
                &harness.session_id,
                HistoryClearScope::Entry(EntryId("entry-a".into()))
            )
            .expect("entry scope")
            .1,
        1
    );
    assert_eq!(
        harness
            .history
            .issue_clear_token(&harness.session_id, HistoryClearScope::All)
            .expect("all scope")
            .1,
        2
    );
    assert_eq!(
        harness
            .history
            .issue_clear_token(
                &harness.session_id,
                HistoryClearScope::Entry(EntryId("missing-entry".into()))
            )
            .expect("empty scope")
            .1,
        0
    );
}

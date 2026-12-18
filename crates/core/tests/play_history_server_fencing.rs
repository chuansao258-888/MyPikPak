#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod playback_common;

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use mypikpak_core::playback::{
    HistoryService, PlayHistoryRemote,
    ports::{PinFuture, PlaybackClock},
};
use mypikpak_domain::{
    error::DomainError,
    playback::{HistoryClearScope, MediaCategory, ServerPlayEvent, ServerPlayPage},
};
use playback_common::{Harness, counting_token_source, entry, with_timeout};
use tokio::sync::Notify;

#[derive(Default)]
struct BlockingHistoryRemote {
    entered: Notify,
    release: Notify,
}

impl PlayHistoryRemote for BlockingHistoryRemote {
    fn list_play<'a>(
        &'a self,
        _page_token: Option<&'a str>,
    ) -> PinFuture<'a, Result<ServerPlayPage, DomainError>> {
        Box::pin(async move {
            self.entered.notify_one();
            self.release.notified().await;
            Ok(ServerPlayPage {
                events: Vec::new(),
                next_page_token: None,
            })
        })
    }

    fn report_play<'a>(
        &'a self,
        _file_id: &'a str,
        _duration_s: u64,
        _position_s: u64,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn delete_play<'a>(&'a self, _ids: &'a [String]) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn clear_play<'a>(&'a self) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

struct AccountScopedPages(AtomicUsize);

impl PlayHistoryRemote for AccountScopedPages {
    fn list_play<'a>(
        &'a self,
        _page_token: Option<&'a str>,
    ) -> PinFuture<'a, Result<ServerPlayPage, DomainError>> {
        Box::pin(async move {
            let position = if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
                5
            } else {
                20
            };
            Ok(ServerPlayPage {
                events: vec![ServerPlayEvent {
                    event_id: format!("event-{position}"),
                    file_id: "v1".into(),
                    entry: Some(entry("v1", MediaCategory::Video, Some("root"))),
                    play_seconds: position,
                    play_duration: 60,
                    updated_time: "synthetic".into(),
                    thumbnail: None,
                    unavailable: false,
                }],
                next_page_token: None,
            })
        })
    }

    fn report_play<'a>(
        &'a self,
        _file_id: &'a str,
        _duration_s: u64,
        _position_s: u64,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn delete_play<'a>(&'a self, _ids: &'a [String]) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn clear_play<'a>(&'a self) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn server_history_discards_a_response_after_account_session_changes() {
    let harness = Harness::new().await;
    let remote = Arc::new(BlockingHistoryRemote::default());
    let history = Arc::new(
        HistoryService::new(
            Arc::clone(&harness.clock) as Arc<dyn PlaybackClock>,
            counting_token_source(),
            Arc::clone(&harness.session),
        )
        .with_remote(remote.clone()),
    );
    let expected_session_id = harness.session_id.clone();
    let entered = remote.entered.notified();
    let request =
        tokio::spawn(async move { history.list_server_page(&expected_session_id, None).await });

    with_timeout("server history request", entered).await;
    harness.relogin("account-b").await;
    remote.release.notify_one();

    assert_eq!(
        with_timeout("session refence", request).await.unwrap(),
        Err(DomainError::SessionChanged)
    );
}

#[tokio::test]
async fn server_resume_cache_is_isolated_by_account() {
    let harness = Harness::new().await;
    let remote = Arc::new(AccountScopedPages(AtomicUsize::new(0)));
    let history = HistoryService::new(
        Arc::clone(&harness.clock) as Arc<dyn PlaybackClock>,
        counting_token_source(),
        Arc::clone(&harness.session),
    )
    .with_remote(remote.clone());

    history
        .list_server_page(&harness.session_id, None)
        .await
        .unwrap();
    let account_b_session = harness.relogin("account-b").await;

    assert_eq!(
        with_timeout(
            "account B resume lookup",
            history.resume_position_ms(&account_b_session, "v1"),
        )
        .await,
        Some(20_000)
    );
    assert_eq!(remote.0.load(Ordering::Relaxed), 2);
}

fn history_event(position: u64) -> ServerPlayEvent {
    ServerPlayEvent {
        event_id: format!("event-{position}"),
        file_id: "v1".into(),
        entry: Some(entry("v1", MediaCategory::Video, Some("root"))),
        play_seconds: position,
        play_duration: 60,
        updated_time: "synthetic".into(),
        thumbnail: None,
        unavailable: false,
    }
}

/// Always answers with the same continuation token, as a broken provider would.
struct RepeatingCursorRemote {
    calls: AtomicUsize,
}

impl PlayHistoryRemote for RepeatingCursorRemote {
    fn list_play<'a>(
        &'a self,
        _page_token: Option<&'a str>,
    ) -> PinFuture<'a, Result<ServerPlayPage, DomainError>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            Ok(ServerPlayPage {
                events: vec![history_event(1)],
                next_page_token: Some("stuck".into()),
            })
        })
    }

    fn report_play<'a>(
        &'a self,
        _file_id: &'a str,
        _duration_s: u64,
        _position_s: u64,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn delete_play<'a>(&'a self, _ids: &'a [String]) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn clear_play<'a>(&'a self) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn history_server_pagination_rejects_duplicate_cursor() {
    let harness = Harness::new().await;
    let remote = Arc::new(RepeatingCursorRemote {
        calls: AtomicUsize::new(0),
    });
    let history = HistoryService::new(
        Arc::clone(&harness.clock) as Arc<dyn PlaybackClock>,
        counting_token_source(),
        Arc::clone(&harness.session),
    )
    .with_remote(remote.clone());

    let result = with_timeout(
        "duplicate cursor pagination",
        history.issue_server_clear_token(&harness.session_id, HistoryClearScope::All),
    )
    .await;

    assert_eq!(result, Err(DomainError::DriveInvalidResponse));
    assert_eq!(
        remote.calls.load(Ordering::Relaxed),
        2,
        "BA-11: the repeated token must stop the walk on the second page, not loop"
    );
}

/// Serves one page, then parks the second page until the test releases it.
struct TwoPageRemote {
    calls: AtomicUsize,
    entered: Notify,
    release: Notify,
}

impl PlayHistoryRemote for TwoPageRemote {
    fn list_play<'a>(
        &'a self,
        _page_token: Option<&'a str>,
    ) -> PinFuture<'a, Result<ServerPlayPage, DomainError>> {
        let first = self.calls.fetch_add(1, Ordering::Relaxed) == 0;
        Box::pin(async move {
            if first {
                return Ok(ServerPlayPage {
                    events: vec![history_event(1)],
                    next_page_token: Some("page-2".into()),
                });
            }
            self.entered.notify_one();
            self.release.notified().await;
            Ok(ServerPlayPage {
                events: vec![history_event(2)],
                next_page_token: None,
            })
        })
    }

    fn report_play<'a>(
        &'a self,
        _file_id: &'a str,
        _duration_s: u64,
        _position_s: u64,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn delete_play<'a>(&'a self, _ids: &'a [String]) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn clear_play<'a>(&'a self) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn history_server_pagination_stops_on_session_change() {
    let harness = Harness::new().await;
    let remote = Arc::new(TwoPageRemote {
        calls: AtomicUsize::new(0),
        entered: Notify::new(),
        release: Notify::new(),
    });
    let history = Arc::new(
        HistoryService::new(
            Arc::clone(&harness.clock) as Arc<dyn PlaybackClock>,
            counting_token_source(),
            Arc::clone(&harness.session),
        )
        .with_remote(remote.clone()),
    );

    let expected_session_id = harness.session_id.clone();
    let pagination = tokio::spawn({
        let history = Arc::clone(&history);
        async move {
            history
                .issue_server_clear_token(&expected_session_id, HistoryClearScope::All)
                .await
        }
    });

    with_timeout("second page request", remote.entered.notified()).await;
    harness.relogin("account-b").await;
    remote.release.notify_one();

    assert_eq!(
        with_timeout("session change pagination", pagination)
            .await
            .unwrap(),
        Err(DomainError::SessionChanged)
    );
    assert_eq!(
        remote.calls.load(Ordering::Relaxed),
        2,
        "BA-11: no page is requested after the session changed mid-walk"
    );
}

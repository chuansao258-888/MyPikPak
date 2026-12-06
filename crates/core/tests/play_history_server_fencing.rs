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
    playback::{MediaCategory, ServerPlayEvent, ServerPlayPage},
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

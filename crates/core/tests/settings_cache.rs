#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;
mod settings_common;

use std::sync::Arc;

use mypikpak_core::search::SearchService;
use mypikpak_domain::{drive::EntryKind, search::SearchIndexPhase};
use search_common::{Fixture as SearchFixture, entry};
use settings_common::with_timeout;

#[tokio::test]
async fn clear_account_isolates_accounts_cancels_build_and_suppresses_auto_rebuild() {
    let search_fixture = SearchFixture::new();
    let sid_a = search_fixture.login("synthetic-a").await;

    search_fixture.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "a1",
            "Alpha.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
        false,
        false,
    );
    assert_eq!(
        search_fixture.settled_build(&sid_a).await,
        SearchIndexPhase::Active
    );
    // PERF-R5c: first cache_bytes returns None and schedules background recompute; wait bounded.
    search_fixture
        .service
        .set_cache_bytes_debounce_for_test(std::time::Duration::from_millis(1));
    assert_eq!(search_fixture.service.cache_bytes(&sid_a).unwrap(), None);
    let mut a_bytes = None;
    for _ in 0..500 {
        if let Some(bytes) = search_fixture.service.cache_bytes(&sid_a).unwrap() {
            a_bytes = Some(bytes);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(a_bytes.is_some_and(|b| b > 0));

    // Record history for account A to verify clear_account preserves history.
    with_timeout(search_fixture.service.query(&sid_a, "Alpha", None, None))
        .await
        .unwrap();
    search_fixture.drain().await;
    assert_eq!(
        search_fixture.service.history_list(&sid_a).unwrap().len(),
        1
    );
    search_fixture.logout(&sid_a).await;

    // Log into account B and build its index too.
    let sid_b = search_fixture.login("synthetic-b").await;
    search_fixture.source.add(
        "synthetic-b",
        "__root__",
        entry(
            "b1",
            "Beta.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
        false,
        false,
    );
    assert_eq!(
        search_fixture.settled_build(&sid_b).await,
        SearchIndexPhase::Active
    );
    assert_eq!(search_fixture.service.cache_bytes(&sid_b).unwrap(), None);
    let mut b_bytes = 0;
    for _ in 0..500 {
        if let Some(bytes) = search_fixture.service.cache_bytes(&sid_b).unwrap() {
            b_bytes = bytes;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(b_bytes > 0);
    search_fixture.logout(&sid_b).await;

    // Switch back to A, start a gated rebuild, then clear_account mid-build.
    let sid_a2 = search_fixture.login("synthetic-a").await;
    let (observed, release) = search_fixture.source.arm_gate();
    let svc: Arc<SearchService> = Arc::clone(&search_fixture.service);
    svc.rebuild(&sid_a2).unwrap();
    with_timeout(observed).await.unwrap();

    let remaining = svc.clear_account(&sid_a2).unwrap();
    assert_eq!(remaining, 0);
    let _ = release.send(());
    search_fixture.drain().await;

    // Account A is NotBuilt and status() does NOT auto-rebuild.
    let status_a = svc.status(&sid_a2).unwrap();
    assert_eq!(status_a.phase, SearchIndexPhase::NotBuilt);
    search_fixture.drain().await;
    assert_eq!(
        svc.status(&sid_a2).unwrap().phase,
        SearchIndexPhase::NotBuilt
    );

    // History for A is preserved.
    assert_eq!(svc.history_list(&sid_a2).unwrap().len(), 1);

    // Explicit rebuild lifts suppression and succeeds.
    svc.rebuild(&sid_a2).unwrap();
    assert_eq!(
        search_fixture.settled_build(&sid_a2).await,
        SearchIndexPhase::Active
    );
    // PERF-R5b/R5c: cache_bytes serves the last estimate (or None if never computed)
    // and refreshes in the background after the debounce; wait (bounded) for the recomputed value.
    svc.set_cache_bytes_debounce_for_test(std::time::Duration::from_millis(1));
    svc.cache_bytes(&sid_a2).unwrap();
    let mut refreshed = 0;
    for _ in 0..500 {
        if let Some(bytes) = svc.cache_bytes(&sid_a2).unwrap()
            && bytes > 0
        {
            refreshed = bytes;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(refreshed > 0);
    search_fixture.logout(&sid_a2).await;

    // Account B was never touched.
    let sid_b2 = search_fixture.login("synthetic-b").await;
    assert_eq!(svc.cache_bytes(&sid_b2).unwrap(), Some(b_bytes));
    assert_eq!(svc.status(&sid_b2).unwrap().phase, SearchIndexPhase::Active);
}

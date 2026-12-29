#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use std::sync::atomic::Ordering::Relaxed;

use mypikpak_domain::{
    drive::EntryKind,
    search::{
        CoverageCompleteness, CoverageReason, CoverageSource, SearchCoverage, SearchIndexPhase,
    },
};

use search_common::{Fixture, entry};

#[tokio::test]
async fn building_generation_is_queryable_while_building_and_dedupes_over_active() {
    let fixture = Fixture::new();
    let session = fixture.login("synthetic-a").await;
    fixture.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "g1-file",
            "海边日记",
            EntryKind::File,
            Some("2026-11-22T10:00:00+08:00"),
        ),
        false,
        false,
    );
    assert_eq!(
        fixture.settled_build(&session).await,
        SearchIndexPhase::Active
    );
    let first = fixture
        .service
        .query(&session, "海边", None, None)
        .await
        .unwrap();
    assert_eq!(first.hits.len(), 1);
    assert_eq!(first.coverage.source, CoverageSource::Local);
    let generation_one = fixture.store.active("synthetic-a").unwrap().generation;

    // G2 build while G1 is active: G2's written entries are also queryable,
    // and G2 wins when deduping by entry_id.
    fixture.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "g1-file",
            "海边日记-新版",
            EntryKind::File,
            Some("2026-11-23T10:00:00+08:00"),
        ),
        false,
        false,
    );
    let (observed, release) = fixture.source.arm_gate();
    fixture.service.clone().rebuild(&session).unwrap();
    observed.await.unwrap();
    let status = fixture.service.clone().status(&session).unwrap();
    assert_eq!(status.phase, SearchIndexPhase::Building);
    let during = fixture
        .service
        .query(&session, "海边", None, None)
        .await
        .unwrap();
    assert_eq!(during.hits.len(), 1);
    assert_eq!(during.hits[0].entry.id, "g1-file");
    release.send(()).unwrap();
    assert_eq!(
        fixture.settled_build(&session).await,
        SearchIndexPhase::Active
    );
    // Activation replaced the account's generations atomically: exactly one
    // row remains and it is the new generation.
    assert_ne!(
        fixture.store.active("synthetic-a").unwrap().generation,
        generation_one
    );
    assert_eq!(
        fixture.store.generations.lock().unwrap()["synthetic-a"].len(),
        1
    );
}

#[tokio::test]
async fn failure_cancel_duplicate_cursor_and_account_switch_keep_the_previous_generation() {
    // Failure: old generation keeps serving, the new one leaves zero rows.
    let fixture = Fixture::new();
    let session = fixture.login("synthetic-a").await;
    fixture.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "keep",
            "旧文件",
            EntryKind::File,
            Some("2026-11-01T00:00:00Z"),
        ),
        false,
        false,
    );
    fixture.settled_build(&session).await;
    let _keep_generation = fixture.store.active("synthetic-a").unwrap().generation;
    let failing = Fixture::new();
    let session = failing.login("synthetic-a").await;
    failing.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "keep2",
            "保留",
            EntryKind::File,
            Some("2026-11-01T00:00:00Z"),
        ),
        false,
        false,
    );
    failing.settled_build(&session).await;
    let keep = failing.store.active("synthetic-a").unwrap().generation;
    failing.source.fail_next_call();
    failing.service.clone().rebuild(&session).unwrap();
    let phase = failing.settled_build(&session).await;
    if phase != SearchIndexPhase::Failed {
        dbg!(
            &*failing.store.generations.lock().unwrap(),
            failing.source.calls.load(Relaxed),
            failing.store.record_calls.load(Relaxed)
        );
        let status = failing.service.clone().status(&session).unwrap();
        dbg!(&status);
    }
    assert_eq!(phase, SearchIndexPhase::Failed);
    let status = failing.service.clone().status(&session).unwrap();
    assert_eq!(status.last_error.as_deref(), Some("network_failed"));
    assert_eq!(
        failing.store.active("synthetic-a").unwrap().generation,
        keep
    );
    let answered = failing
        .service
        .query(&session, "保留", None, None)
        .await
        .unwrap();
    assert_eq!(answered.hits.len(), 1);
    assert_eq!(
        answered.coverage.completeness,
        CoverageCompleteness::Complete
    );

    // Cancel: idempotent, keeps G1, marks the new generation failed('cancelled').
    let cancelled = Fixture::new();
    let session = cancelled.login("synthetic-b").await;
    cancelled.source.add(
        "synthetic-b",
        "__root__",
        entry(
            "b-keep",
            "保留",
            EntryKind::File,
            Some("2026-11-02T00:00:00Z"),
        ),
        false,
        false,
    );
    cancelled.settled_build(&session).await;
    let keep = cancelled.store.active("synthetic-b").unwrap().generation;
    let (observed, release) = cancelled.source.arm_gate();
    cancelled.service.clone().rebuild(&session).unwrap();
    observed.await.unwrap();
    let status = cancelled.service.cancel_rebuild(&session).unwrap();
    assert_eq!(status.phase, SearchIndexPhase::Failed);
    assert_eq!(status.last_error.as_deref(), Some("cancelled"));
    assert_eq!(
        cancelled.store.active("synthetic-b").unwrap().generation,
        keep
    );
    // Idempotent second cancel.
    cancelled.service.cancel_rebuild(&session).unwrap();
    release.send(()).unwrap();
    cancelled.drain().await;
    assert_eq!(
        cancelled.store.active("synthetic-b").unwrap().generation,
        keep
    );

    // Duplicate directory cursor: never activates; coverage none on an empty account.
    let looping = Fixture::new();
    let session = looping.login("synthetic-c").await;
    looping.source.loop_root("synthetic-c");
    assert_eq!(
        looping.settled_build(&session).await,
        SearchIndexPhase::Failed
    );
    let status = looping.service.clone().status(&session).unwrap();
    assert_eq!(status.last_error.as_deref(), Some("duplicate_cursor"));
    assert!(looping.store.active("synthetic-c").is_none());
    let empty = looping
        .service
        .query(&session, "c", None, None)
        .await
        .unwrap();
    assert!(empty.hits.is_empty());
    assert_eq!(empty.coverage, SearchCoverage::NOT_BUILT);

    // Account switch mid-build: the stale generation can never activate.
    let switched = Fixture::new();
    let session_a = switched.login("synthetic-a").await;
    switched.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "a-keep",
            "账号A",
            EntryKind::File,
            Some("2026-11-03T00:00:00Z"),
        ),
        false,
        false,
    );
    switched.settled_build(&session_a).await;
    let keep = switched.store.active("synthetic-a").unwrap().generation;
    let (observed, release) = switched.source.arm_gate();
    switched.service.clone().rebuild(&session_a).unwrap();
    observed.await.unwrap();
    switched.logout(&session_a).await;
    release.send(()).unwrap();
    // The builder records the failure on the blocking pool, so a fixed yield
    // count can expire first under load; wait for the record itself (BA-10).
    let failed = || {
        let generations = switched.store.generations.lock().unwrap();
        generations["synthetic-a"]
            .iter()
            .any(|g| g.state == mypikpak_core::search::GenerationState::Failed)
    };
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    while !failed() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    let generations = switched.store.generations.lock().unwrap();
    let list = generations.get("synthetic-a").unwrap();
    assert_eq!(
        list.iter()
            .filter(|g| g.state == mypikpak_core::search::GenerationState::Active)
            .count(),
        1
    );
    assert_eq!(
        list.iter()
            .find(|g| g.state == mypikpak_core::search::GenerationState::Active)
            .unwrap()
            .generation,
        keep
    );
    assert!(
        list.iter()
            .any(|g| g.state == mypikpak_core::search::GenerationState::Failed)
    );
}

#[tokio::test]
async fn first_generation_shows_written_entries_and_auto_builds_once() {
    let fixture = Fixture::new();
    let session = fixture.login("synthetic-a").await;
    let (observed, release) = fixture.source.arm_gate();
    // The first status call auto-starts exactly one background build.
    let status = fixture.service.clone().status(&session).unwrap();
    assert_eq!(status.phase, SearchIndexPhase::Building);
    assert_eq!(status.coverage, SearchCoverage::NOT_BUILT);
    let half = fixture
        .service
        .query(&session, "任何", None, None)
        .await
        .unwrap();
    assert!(half.hits.is_empty());
    observed.await.unwrap();
    // A second status must not launch a parallel build (single flight).
    let before = fixture.source.calls.load(Relaxed);
    fixture.service.clone().status(&session).unwrap();
    fixture.service.clone().rebuild(&session).unwrap();
    assert_eq!(fixture.source.calls.load(Relaxed), before);
    release.send(()).unwrap();
    assert_eq!(
        fixture.settled_build(&session).await,
        SearchIndexPhase::Active
    );
}

#[tokio::test]
async fn coverage_limit_activates_partial_and_tags_even_with_zero_hits() {
    assert_eq!(mypikpak_core::search::INDEX_ENTRY_LIMIT, 5_000_000);
    let fixture = Fixture::new();
    fixture.service.set_entry_limit_for_test(1_200);
    let session = fixture.login("synthetic-a").await;
    for index in 0..1_202 {
        fixture.source.add(
            "synthetic-a",
            "__root__",
            entry(
                &format!("bulk-{index:05}"),
                &format!("批量{index:05}"),
                EntryKind::File,
                Some("2026-01-01T00:00:00Z"),
            ),
            false,
            false,
        );
    }
    assert_eq!(
        fixture.settled_build(&session).await,
        SearchIndexPhase::Active
    );
    let status = fixture.service.clone().status(&session).unwrap();
    assert_eq!(status.coverage.source, CoverageSource::Local);
    assert_eq!(status.coverage.completeness, CoverageCompleteness::Partial);
    assert_eq!(status.coverage.reason, Some(CoverageReason::Limit));
    let page = fixture
        .service
        .query(&session, "批量", None, None)
        .await
        .unwrap();
    assert_eq!(page.coverage.completeness, CoverageCompleteness::Partial);
    let nomatch = fixture
        .service
        .query(&session, "不存在", None, None)
        .await
        .unwrap();
    assert!(nomatch.hits.is_empty());
    assert_eq!(
        nomatch.coverage, status.coverage,
        "zero results keep the partial tag"
    );
}

#[tokio::test]
async fn sign_in_auto_starts_exactly_one_build() {
    let fixture = Fixture::new();
    let session = fixture.login("synthetic-a").await;
    let (observed, release) = fixture.source.arm_gate();
    fixture.service.clone().on_sign_in(&session);
    fixture.service.clone().on_sign_in(&session);
    observed.await.unwrap();
    assert_eq!(fixture.source.calls.load(Relaxed), 1);
    release.send(()).unwrap();
    assert_eq!(
        fixture.settled_build(&session).await,
        SearchIndexPhase::Active
    );
}

#[tokio::test]
async fn lc113_a_finished_index_tells_the_root() {
    let fixture = Fixture::new();
    let session = fixture.login("lc113-events").await;
    let mut events = fixture.service.subscribe_drive_changes();
    assert_eq!(
        fixture.settled_build(&session).await,
        SearchIndexPhase::Active
    );
    let event = tokio::time::timeout(std::time::Duration::from_secs(5), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(event.account_scope, "lc113-events");
    assert_eq!(event.parents, vec![None]);
    assert!(event.facets.is_empty());
    assert!(events.try_recv().is_err());

    fixture.source.fail_next_call();
    fixture.service.clone().rebuild(&session).unwrap();
    assert_eq!(
        fixture.settled_build(&session).await,
        SearchIndexPhase::Failed
    );
    fixture.drain().await;
    assert!(events.try_recv().is_err());

    let (observed, release) = fixture.source.arm_gate();
    fixture.service.clone().rebuild(&session).unwrap();
    observed.await.unwrap();
    fixture.service.cancel_rebuild(&session).unwrap();
    release.send(()).unwrap();
    fixture.drain().await;
    assert!(events.try_recv().is_err());
}

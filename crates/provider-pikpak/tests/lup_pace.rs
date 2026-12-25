#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! LUP L2 at the provider: every create takes a pass, and every answer of an
//! upload step reaches the gate before it becomes a `DomainError`.

mod common;
mod tcommon;

use std::sync::Arc;

use common::{Fake, resp};
use mypikpak_core::transfers::{
    UploadAnswer, UploadPace, UploadPaceReason, UploadPaceState, UploadQuota,
    ports::{UploadPlan, UploadRemote},
};
use mypikpak_domain::{error::DomainError, transfers::OperationId};
use mypikpak_provider_pikpak::{
    ApiResponse, ObjectError, TransportError, http_port::RETRY_AFTER_MS_FIELD,
};
use serde_json::json;
use tcommon::{
    FixedClock, NOW, ObjectFake, UploadHarness, account, folder_body, harness_with_api, page_body,
    plan_err, probe, probe_resumable_body, target, whole, write,
};

const WAIT_MS: u64 = 95_000;

fn operation() -> OperationId {
    OperationId("op-1".to_owned())
}

/// The gate of an engine that has let `op-1` start.
fn gated(h: &UploadHarness) -> Arc<UploadPace> {
    let pace = Arc::new(UploadPace::new(Arc::new(FixedClock::new(NOW))));
    h.up.bind_pace(pace.clone());
    assert!(pace.admit(&operation()));
    pace
}

fn resumable() -> ApiResponse {
    resp(200, probe_resumable_body("task-1"))
}

fn empty_page() -> ApiResponse {
    resp(200, page_body(vec![], ""))
}

fn too_often() -> ApiResponse {
    resp(
        429,
        json!({"error": "rate_limit_exceeded", RETRY_AFTER_MS_FIELD: WAIT_MS}),
    )
}

fn posts(h: &UploadHarness) -> usize {
    h.api
        .requests()
        .iter()
        .filter(|request| request.method == "POST")
        .count()
}

#[tokio::test(start_paused = true)]
async fn lup_b20_each_create_takes_a_pass_of_its_own() {
    // A repeated create, and the create of a folder before the one of the file.
    let repeated = vec![
        Ok(resp(500, json!({"error": "internal", "error_code": 13}))),
        Ok(empty_page()),
        Ok(resumable()),
    ];
    let in_a_folder = vec![
        Ok(empty_page()),
        Ok(resp(200, json!({"file": folder_body("dir-1", "pics")}))),
        Ok(resumable()),
    ];
    for (script, dir) in [(repeated, ""), (in_a_folder, "pics")] {
        let h = harness_with_api(Fake::make(script), ObjectFake::new());
        let pace = Arc::new(UploadPace::unbound());
        h.up.bind_pace(pace.clone());
        // One create per minute.
        pace.set_quotas(&[UploadQuota {
            limit: 100,
            rest: 11,
            left_ms: 60_000,
        }]);
        let begun = tokio::time::Instant::now();
        let (file, place) = (operation(), target(dir));
        let plan =
            h.up.probe_instant(&account(), &write(&file, &place, 3))
                .await
                .unwrap();
        assert!(matches!(plan, UploadPlan::Whole));
        assert_eq!(posts(&h), 2);
        assert_eq!(begun.elapsed().as_secs(), 60);
    }
}

#[tokio::test]
async fn lup_b20_a_closed_gate_sends_no_create() {
    // The folder is looked for, but not created.
    for (script, dir) in [(vec![], ""), (vec![Ok(empty_page())], "pics")] {
        let h = harness_with_api(Fake::make(script), ObjectFake::new());
        let pace = gated(&h);
        pace.report(
            &OperationId("other".to_owned()),
            UploadAnswer::Slowed {
                retry_after_ms: None,
            },
        );
        let error = plan_err(probe(&h, "op-1", &target(dir), 3).await);
        assert_eq!(error, DomainError::RateLimited);
        assert_eq!(posts(&h), 0);
    }
}

#[tokio::test]
async fn lup_b22_lup_b23_a_refused_create_closes_the_gate_and_is_not_repeated() {
    let h = harness_with_api(Fake::make(vec![Ok(too_often())]), ObjectFake::new());
    let pace = gated(&h);
    let error = plan_err(probe(&h, "op-1", &target(""), 3).await);
    assert_eq!(error, DomainError::RateLimitedFor(WAIT_MS));
    assert_eq!(h.api.count(), 1);
    assert!(h.delays.lock().unwrap().is_empty());
    let view = pace.view();
    assert_eq!(view.reason, Some(UploadPaceReason::Slowed));
    assert_eq!(view.resumes_at_ms, Some(NOW + WAIT_MS));
    assert!(pace.end(&operation(), false), "it goes back to the queue");
}

#[tokio::test]
async fn lup_b22_429_and_503_of_the_object_storage_close_the_gate() {
    for status in [429, 503] {
        let h = harness_with_api(Fake::make(vec![Ok(resumable())]), ObjectFake::new());
        let pace = gated(&h);
        probe(&h, "op-1", &target(""), 3).await.unwrap();
        h.object.fail_put(ObjectError::Status(status));
        let sent = whole(&h, "op-1", &target(""), 3, vec![1, 2, 3]).await;
        assert!(matches!(
            sent,
            Err(DomainError::RateLimited | DomainError::NetworkFailed)
        ));
        assert_eq!(pace.view().reason, Some(UploadPaceReason::Slowed));
        assert_eq!(h.object.events().len(), 1);
        assert_eq!(h.api.count(), 1);
    }
}

#[tokio::test]
async fn lup_b22_a_refused_poll_closes_the_gate_and_is_not_repeated() {
    let h = harness_with_api(
        Fake::make(vec![Ok(resumable()), Ok(too_often())]),
        ObjectFake::new(),
    );
    let pace = gated(&h);
    probe(&h, "op-1", &target(""), 3).await.unwrap();
    let sent = whole(&h, "op-1", &target(""), 3, vec![1, 2, 3]).await;
    assert_eq!(sent.err(), Some(DomainError::OutcomeUnknown));
    assert_eq!(h.api.count(), 2);
    let view = pace.view();
    assert_eq!(view.reason, Some(UploadPaceReason::Slowed));
    assert_eq!(view.resumes_at_ms, Some(NOW + WAIT_MS));
}

#[tokio::test]
async fn lup_b29_only_a_5xx_on_three_files_closes_the_gate() {
    let h = harness_with_api(
        Fake::make(vec![
            Ok(resp(503, json!({"error": "unavailable"}))),
            Ok(empty_page()),
            Ok(resumable()),
        ]),
        ObjectFake::new(),
    );
    let pace = gated(&h);
    probe(&h, "op-1", &target(""), 3).await.unwrap();
    assert_eq!(pace.view().state, UploadPaceState::Open);
    // Stored bytes clear the count; three other files in a row fill it again.
    pace.report(&operation(), UploadAnswer::Stored);
    for name in ["op-2", "op-3", "op-4"] {
        assert_eq!(pace.view().state, UploadPaceState::Open);
        let other = OperationId(name.into());
        assert!(pace.admit(&other));
        pace.report(&other, UploadAnswer::Broken);
    }
    assert_eq!(pace.view().reason, Some(UploadPaceReason::Slowed));
}

#[tokio::test]
async fn lup_b24_requests_without_an_answer_close_the_gate() {
    // The create, the three tries of the check by name, the create again.
    let h = harness_with_api(
        Fake::make((0..5).map(|_| Err(TransportError)).collect()),
        ObjectFake::new(),
    );
    let pace = gated(&h);
    assert!(probe(&h, "op-1", &target(""), 3).await.is_err());
    assert_eq!(h.api.count(), 5, "nothing is sent through a closed gate");
    assert_eq!(pace.view().reason, Some(UploadPaceReason::Network));
    assert!(pace.end(&operation(), false), "it goes back to the queue");
}

#[tokio::test]
async fn lup_b25_a_full_drive_closes_the_gate_until_the_user_goes_on() {
    let h = harness_with_api(
        Fake::make(vec![Ok(resp(
            400,
            json!({"error": "file_space_not_enough", "error_code": 8}),
        ))]),
        ObjectFake::new(),
    );
    let pace = gated(&h);
    let error = plan_err(probe(&h, "op-1", &target(""), 3).await);
    assert_eq!(error, DomainError::DriveSpaceFull);
    let view = pace.view();
    assert_eq!(view.reason, Some(UploadPaceReason::Space));
    assert_eq!(view.resumes_at_ms, None);
}

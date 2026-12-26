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
    ports::{UploadPlan, UploadRemote, UploadRemoteRef},
};
use mypikpak_domain::{error::DomainError, transfers::OperationId};
use mypikpak_provider_pikpak::{
    ApiResponse, ObjectError, TransportError, http_port::RETRY_AFTER_MS_FIELD,
};
use serde_json::json;
use tcommon::{
    FixedClock, NOW, ObjectFake, UploadHarness, account, folder_body, harness_with_api, page_body,
    plan_err, probe, probe_resumable_body, target, upload_task_body, whole, write,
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
            &operation(),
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
    // The create and the first two tries of the check by name close the gate.
    let h = harness_with_api(
        Fake::make((0..5).map(|_| Err(TransportError)).collect()),
        ObjectFake::new(),
    );
    let pace = gated(&h);
    assert!(probe(&h, "op-1", &target(""), 3).await.is_err());
    assert_eq!(h.api.count(), 3, "nothing is sent through a closed gate");
    assert_eq!(pace.view().reason, Some(UploadPaceReason::Network));
    assert!(pace.end(&operation(), false), "it goes back to the queue");
}

/// PACE1-3: upload directory/entry/receipt reads go through `PacedFile::read`,
/// report raw status and `Retry-After`, and stop repeating once `is_cut()`.
#[tokio::test]
async fn lup_b22_lup_b23_upload_reads_report_retry_after_and_stop_when_cut() {
    let wait_120s: u64 = 120_000;
    let limited_120s = || {
        resp(
            429,
            json!({"error": "rate_limit_exceeded", RETRY_AFTER_MS_FIELD: wait_120s}),
        )
    };

    // 1. ensure_relative_dir's GET /drive/v1/files reports Retry-After and does not retry.
    let h = harness_with_api(Fake::make(vec![Ok(limited_120s())]), ObjectFake::new());
    let pace = gated(&h);
    let error = plan_err(probe(&h, "op-1", &target("pics"), 3).await);
    assert_eq!(error, DomainError::RateLimitedFor(wait_120s));
    assert_eq!(h.api.count(), 1);
    assert!(h.delays.lock().unwrap().is_empty());
    assert_eq!(pace.view().reason, Some(UploadPaceReason::Slowed));
    assert_eq!(pace.view().resumes_at_ms, Some(NOW + wait_120s));

    // 2. read_receipt's GET /drive/v1/files/{id} reports Retry-After and does not repeat.
    let h = harness_with_api(
        Fake::make(vec![
            Ok(resumable()),
            Ok(resp(200, upload_task_body("PHASE_TYPE_COMPLETE", "f-9"))),
            Ok(limited_120s()),
        ]),
        ObjectFake::new(),
    );
    let pace = gated(&h);
    probe(&h, "op-1", &target(""), 3).await.unwrap();
    let sent = whole(&h, "op-1", &target(""), 3, vec![1, 2, 3]).await;
    assert_eq!(sent.err(), Some(DomainError::OutcomeUnknown));
    assert_eq!(h.api.count(), 3);
    assert_eq!(*h.delays.lock().unwrap(), vec![300]);
    assert_eq!(pace.view().reason, Some(UploadPaceReason::Slowed));
    assert_eq!(pace.view().resumes_at_ms, Some(NOW + wait_120s));

    // 3. upload_result_by_ref's GET /drive/v1/files/{id} reports Retry-After and does not retry.
    let h = harness_with_api(Fake::make(vec![Ok(limited_120s())]), ObjectFake::new());
    let pace = gated(&h);
    let reference = UploadRemoteRef {
        remote_file_id: Some("f-9".to_owned()),
        task_id: None,
        receipt: None,
    };
    let err =
        h.up.get_upload_result_by_ref(&account(), &operation(), &reference)
            .await
            .unwrap_err();
    assert_eq!(err, DomainError::RateLimitedFor(wait_120s));
    assert_eq!(h.api.count(), 1);
    assert!(h.delays.lock().unwrap().is_empty());
    assert_eq!(pace.view().resumes_at_ms, Some(NOW + wait_120s));

    // 4. create_folder cut by a 5xx does not send its by-name check.
    let h = harness_with_api(
        Fake::make(vec![
            Ok(empty_page()),
            Ok(resp(500, json!({"error": "internal"}))),
        ]),
        ObjectFake::new(),
    );
    let pace = gated(&h);
    pace.report(&operation(), UploadAnswer::Stored);
    for name in ["op-a", "op-b"] {
        let other = OperationId(name.to_owned());
        assert!(pace.admit(&other));
        pace.report(&other, UploadAnswer::Broken);
    }
    let error = plan_err(probe(&h, "op-1", &target("pics"), 3).await);
    assert_eq!(error, DomainError::OutcomeUnknown);
    assert_eq!(h.api.count(), 2);
    assert_eq!(pace.view().reason, Some(UploadPaceReason::Slowed));

    // 5. A create cut on 5xx skips its by-name check but keeps the ambiguous mark.
    let landed = json!({
        "id": "f-landed",
        "kind": "drive#file",
        "name": "a.bin",
        "size": "3",
        "hash": "hash-1",
        "phase": "PHASE_TYPE_COMPLETE"
    });
    let h = harness_with_api(
        Fake::make(vec![
            Ok(resp(500, json!({"error": "internal"}))),
            Ok(resp(200, page_body(vec![landed], ""))),
        ]),
        ObjectFake::new(),
    );
    let pace = gated(&h);
    pace.report(&operation(), UploadAnswer::Stored);
    for name in ["op-a", "op-b"] {
        let other = OperationId(name.to_owned());
        assert!(pace.admit(&other));
        pace.report(&other, UploadAnswer::Broken);
    }
    let error = plan_err(probe(&h, "op-1", &target(""), 3).await);
    assert_eq!(error, DomainError::RateLimited);
    assert_eq!(h.api.count(), 1);
    let fresh = gated(&h);
    let plan = probe(&h, "op-1", &target(""), 3).await.unwrap();
    assert!(matches!(plan, UploadPlan::InstantHit));
    assert_eq!(h.api.count(), 2);
    assert_eq!(posts(&h), 1);
    assert_eq!(fresh.view().state, UploadPaceState::Open);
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

#[tokio::test(start_paused = true)]
async fn lup_b38_job_lists_keep_the_server_deadline() {
    use mypikpak_core::transfers::ports::{Clock, TransferFuture};
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    struct ListClock(AtomicU64);
    impl Clock for ListClock {
        fn now_ms(&self) -> u64 {
            self.0.load(Relaxed)
        }

        fn sleep_until(&self, _: u64) -> TransferFuture<'_, ()> {
            Box::pin(std::future::pending())
        }
    }

    for wait in [120_000, 20_000] {
        for resolve_first in [false, true] {
            let mut script = Vec::new();
            if resolve_first {
                script.push(resp(
                    200,
                    page_body(vec![folder_body("folder", "pics")], ""),
                ));
                script.push(empty_page());
            }
            script.extend([
                resp(
                    429,
                    json!({"error": "rate_limit_exceeded", RETRY_AFTER_MS_FIELD: wait}),
                ),
                empty_page(),
            ]);
            let h = harness_with_api(Fake::ok(script), ObjectFake::new());
            let clock = Arc::new(ListClock(AtomicU64::new(NOW)));
            let pace = Arc::new(UploadPace::new(clock.clone()));
            h.up.bind_pace(pace.clone());
            if resolve_first {
                h.up.list_upload_target(&account(), None, "pics")
                    .await
                    .unwrap();
            }
            let before = h.api.count();
            assert_eq!(
                h.up.list_upload_target(&account(), None, "pics")
                    .await
                    .unwrap_err(),
                DomainError::RateLimitedFor(wait)
            );
            assert_eq!(pace.view().resumes_at_ms, Some(NOW + wait));
            clock.0.store(NOW + wait - 1, Relaxed);
            assert!(!pace.admit(&operation()));
            assert!(
                h.up.list_upload_target(&account(), None, "pics")
                    .await
                    .is_err()
            );
            assert_eq!(h.api.count(), before + 1);
            assert!(h.delays.lock().unwrap().is_empty());
        }
    }
}

#[tokio::test(start_paused = true)]
async fn lup_b39_a_closing_during_backoff_or_a_page_prevents_the_next_send() {
    use mypikpak_provider_pikpak::{
        ApiRequest, ApiTransport, PikPakUpload, Sleeper, transport::TransportFuture,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Barrier;

    /// The third field: so many waits pass before one is held.
    #[derive(Clone)]
    struct SendBarrier(Arc<Barrier>, Arc<Barrier>, Arc<AtomicUsize>);

    impl Sleeper for SendBarrier {
        fn sleep(
            &self,
            _: u64,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
            Box::pin(async {
                let passes = self.2.load(Ordering::SeqCst);
                if passes > 0 {
                    self.2.store(passes - 1, Ordering::SeqCst);
                    return;
                }
                self.0.wait().await;
                self.1.wait().await;
            })
        }
    }

    struct PageBarrier {
        api: Fake,
        barrier: Option<SendBarrier>,
    }

    impl ApiTransport for PageBarrier {
        fn send(&self, request: ApiRequest) -> TransportFuture<'_> {
            let first = self.api.count() == 0;
            let result = self.api.send(request);
            Box::pin(async move {
                let result = result.await;
                if first && let Some(barrier) = &self.barrier {
                    barrier.sleep(0).await;
                }
                result
            })
        }
    }

    let cases = [
        Ok(resp(500, json!({"error": "internal"}))),
        Err(TransportError),
        Ok(resp(404, json!({"error": "file_not_found"}))),
        Ok(resp(200, page_body(vec![], "next"))),
        Ok(resp(404, json!({"error": "file_not_found"}))),
    ];
    for (case, first) in cases.into_iter().enumerate() {
        // 2: held in the wait for the receipt; 4: in the one before the first question (PERF-2).
        let receipt = case == 2 || case == 4;
        let sent = if case == 2 { 3 } else { 1 };
        let paged = case == 3;
        let mut script = if receipt {
            vec![
                Ok(resumable()),
                Ok(resp(200, upload_task_body("PHASE_TYPE_COMPLETE", "f-9"))),
            ]
        } else {
            vec![]
        };
        script.extend([first, Ok(empty_page())]);
        let api = Fake::make(script);
        let barrier = SendBarrier(
            Arc::new(Barrier::new(2)),
            Arc::new(Barrier::new(2)),
            Arc::new(AtomicUsize::new(usize::from(case == 2))),
        );
        let transport = PageBarrier {
            api: api.clone(),
            barrier: paged.then(|| barrier.clone()),
        };
        let up = PikPakUpload::with_sleeper(
            transport,
            Arc::new(ObjectFake::new()),
            tcommon::counter_handles().0,
            barrier.clone(),
        );
        let pace = Arc::new(UploadPace::new(Arc::new(FixedClock::new(NOW))));
        up.bind_pace(pace.clone());
        assert!(pace.admit(&operation()));
        pace.report(&operation(), UploadAnswer::Stored);
        let other = OperationId("op-refuses".into());
        assert!(pace.admit(&other));
        for id in ["op-c", "op-d"] {
            assert!(pace.admit(&OperationId(id.into())));
        }

        let worker = async {
            let account = account();
            let op = operation();
            let target = target(if receipt { "" } else { "pics" });
            let write = write(&op, &target, 3);
            if receipt {
                up.probe_instant(&account, &write).await.unwrap();
                assert!(
                    up.upload_whole(&account, &write, vec![1, 2, 3])
                        .await
                        .is_err()
                );
            } else {
                assert!(up.probe_instant(&account, &write).await.is_err());
            }
        };
        let cut = async {
            barrier.0.wait().await;
            assert_eq!(api.count(), sent);
            pace.report(
                &other,
                UploadAnswer::Slowed {
                    retry_after_ms: Some(120_000),
                },
            );
            barrier.1.wait().await;
        };
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            tokio::join!(worker, cut);
        })
        .await
        .unwrap();
        assert_eq!(api.count(), sent);
        assert_eq!(pace.view().resumes_at_ms, Some(NOW + 120_000));
    }
}

#[tokio::test]
async fn pace2_4_non_root_target_validation_reports_the_first_raw_refusal() {
    use mypikpak_domain::drive::EntryId;
    let target = EntryId("folder".into());
    let h = harness_with_api(
        Fake::ok(vec![
            resp(
                429,
                json!({"error": "rate_limit_exceeded", RETRY_AFTER_MS_FIELD: 20_000}),
            ),
            resp(200, folder_body("folder", "pics")),
        ]),
        ObjectFake::new(),
    );
    let pace = gated(&h);
    assert_eq!(
        h.up.upload_target_entry(&operation(), &target)
            .unwrap()
            .await
            .unwrap_err(),
        DomainError::RateLimitedFor(20_000)
    );
    assert_eq!(h.api.count(), 1);
    assert_eq!(pace.view().resumes_at_ms, Some(NOW + 20_000));

    let h = harness_with_api(
        Fake::ok(
            (0..7)
                .map(|_| resp(500, json!({"error": "internal"})))
                .collect(),
        ),
        ObjectFake::new(),
    );
    let pace = gated(&h);
    pace.report(&operation(), UploadAnswer::Stored);
    for (index, op) in [
        operation(),
        OperationId("op-2".into()),
        OperationId("op-3".into()),
    ]
    .into_iter()
    .enumerate()
    {
        if index != 0 {
            assert!(pace.admit(&op));
        }
        assert!(
            h.up.upload_target_entry(&op, &target)
                .unwrap()
                .await
                .is_err()
        );
        assert_eq!(
            pace.view().reason,
            (index == 2).then_some(UploadPaceReason::Slowed)
        );
    }
    assert_eq!(h.api.count(), 7);
}

#[tokio::test]
async fn pace2_5_browsing_repeats_a_long_refusal_even_while_uploads_are_closed() {
    use mypikpak_core::drive::DriveRemote;

    let h = harness_with_api(Fake::ok(vec![too_often()]), ObjectFake::new());
    let pace = gated(&h);
    assert!(probe(&h, "op-1", &target(""), 3).await.is_err());
    let before = pace.view().resumes_at_ms;
    assert_eq!(before, Some(NOW + WAIT_MS));

    let api = Fake::ok(vec![
        resp(
            429,
            json!({"error": "rate_limit_exceeded", RETRY_AFTER_MS_FIELD: 3_600_000}),
        ),
        empty_page(),
    ]);
    let (drive, delays) = common::drive(api.clone());
    drive
        .list_directory(&account(), &Default::default())
        .await
        .unwrap();
    assert_eq!(api.count(), 2);
    assert_eq!(&*delays.lock().unwrap(), &[60_000]);
    assert_eq!(pace.view().resumes_at_ms, before);
}

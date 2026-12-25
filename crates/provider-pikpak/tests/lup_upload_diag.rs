#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod tcommon;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use mypikpak_core::transfers::set_upload_open_counts_for_test;
use mypikpak_domain::error::DomainError;
use mypikpak_provider_pikpak::{
    ObjectCredentials, ObjectStorage, OssHttpPort, OssObjectStorage, SecretText, api_diag,
    http_port::RETRY_AFTER_MS_FIELD,
    transport::oss::{OssHttpFuture, OssHttpRequest, OssHttpResponse},
    upload_diag,
};
use tcommon::{entry_body, harness, probe, probe_resumable_body, target, upload_task_body};

async fn global_lock() -> tokio::sync::MutexGuard<'static, ()> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    LOCK.lock().await
}

struct ScriptedOssHttp(Mutex<VecDeque<OssHttpResponse>>);

impl OssHttpPort for ScriptedOssHttp {
    fn request<'a>(&'a self, _request: OssHttpRequest) -> OssHttpFuture<'a> {
        let response = self
            .0
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(OssHttpResponse {
                status: 200,
                headers: vec![],
                body: vec![],
            });
        Box::pin(async move { Ok(response) })
    }
}

fn sample_credentials() -> ObjectCredentials {
    ObjectCredentials {
        bucket: "bucket-1".to_owned(),
        endpoint: "oss-cn.example.invalid".to_owned(),
        cname: "true".to_owned(),
        object_key: SecretText::new("upload_tmp/OBJECT-KEY"),
        access_key_id: SecretText::new("AKID-SECRET"),
        access_key_secret: SecretText::new("SEC-KEY-SECRET"),
        security_token: SecretText::new("STS-TOKEN-SECRET"),
        expiration: "2026-12-26T12:00:00Z".to_owned(),
    }
}

#[tokio::test]
async fn lup_b01_upload_stages_feed_window_accumulator() {
    let _serial = global_lock().await;
    set_upload_open_counts_for_test(0, 0);
    upload_diag::reset_for_test();
    let _ = api_diag::drain();

    let h = harness(vec![
        probe_resumable_body("task-1"),
        upload_task_body("PHASE_TYPE_RUNNING", ""),
        upload_task_body("PHASE_TYPE_COMPLETE", "f-9"),
        entry_body("f-9", "photo.jpg"),
    ]);
    let tgt = target("");
    probe(&h, "op-lup-1", &tgt, 3).await.unwrap();
    tcommon::harness::whole(&h, "op-lup-1", &tgt, 3, tcommon::harness::bytes(3))
        .await
        .unwrap();

    let window = upload_diag::take_window();
    assert_eq!(window.stages.probe.count, 1);
    assert_eq!(window.stages.put.count, 1);
    assert_eq!(window.stages.poll.count, 2);
    assert_eq!(window.stages.receipt.count, 1);
    assert_eq!(window.refusals, 0);
    // Normal pending poll tick is not counted as an error retry, while its sleep bills wait_ms.
    assert_eq!(window.retries, 0);
    assert!(window.wait_ms >= 1_000, "poll wait_ms={}", window.wait_ms);
}

#[tokio::test]
async fn lup_b02_oss_responses_collect_validated_ratelimit_headers() {
    let _serial = global_lock().await;
    upload_diag::reset_for_test();

    let http = Arc::new(ScriptedOssHttp(Mutex::new(VecDeque::from([
        OssHttpResponse {
            status: 200,
            headers: vec![
                ("RateLimit-Quota-Upload".to_owned(), "500;w=60".to_owned()),
                ("RateLimit-Remaining-Upload".to_owned(), "490".to_owned()),
                ("RateLimit-Invalid".to_owned(), "bad?secret=leak".to_owned()),
                ("X-Secret-Token".to_owned(), "Bearer top-secret".to_owned()),
            ],
            body: vec![],
        },
        OssHttpResponse {
            status: 429,
            headers: vec![
                ("RateLimit-Quota-Upload".to_owned(), "250;w=60".to_owned()),
                ("RateLimit-Remaining-Upload".to_owned(), "0".to_owned()),
                ("Retry-After".to_owned(), "7".to_owned()),
            ],
            body: b"<Error><Code>SlowDown</Code><Message>secret message</Message></Error>".to_vec(),
        },
    ]))));
    let storage = OssObjectStorage::new(http);
    let creds = sample_credentials();
    storage
        .put(&creds, bytes::Bytes::from_static(b"abc"))
        .await
        .unwrap();
    let err = storage
        .put(&creds, bytes::Bytes::from_static(b"abc"))
        .await
        .unwrap_err();
    assert_eq!(err, tcommon::ObjectError::Status(429));

    let quota_lines = upload_diag::drain_quota_lines();
    assert_eq!(
        quota_lines.len(),
        2,
        "first observation + limit change: {quota_lines:?}"
    );
    assert!(
        quota_lines[0].contains("ratelimit-quota-upload=500;w=60"),
        "{}",
        quota_lines[0]
    );
    assert!(
        quota_lines[0].contains("min_rest=490"),
        "{}",
        quota_lines[0]
    );
    assert!(
        quota_lines[1].contains("ratelimit-quota-upload=250;w=60"),
        "{}",
        quota_lines[1]
    );
    assert!(quota_lines[1].contains("min_rest=0"), "{}", quota_lines[1]);
    let joined = quota_lines.join("\n");
    for forbidden in [
        "secret",
        "Bearer",
        "AKID",
        "OBJECT-KEY",
        "ratelimit-invalid",
    ] {
        assert!(!joined.contains(forbidden), "leaked {forbidden}: {joined}");
    }
}

#[tokio::test]
async fn lup_b03_probe_refusal_records_status_code_retry_after_and_queue_counts() {
    let _serial = global_lock().await;
    upload_diag::reset_for_test();
    set_upload_open_counts_for_test(12, 3);

    let api = common::Fake::make(vec![Ok(common::resp(
        429,
        serde_json::json!({
            "error": "rate_limit_exceeded",
            "error_description": "do not log secret description",
            RETRY_AFTER_MS_FIELD: 9_000_u64,
        }),
    ))]);
    let h = tcommon::harness_with_api(api, tcommon::ObjectFake::new());
    let err = tcommon::plan_err(probe(&h, "op-refuse", &target(""), 100).await);
    assert_eq!(err, DomainError::RateLimited);

    let lines = upload_diag::drain_refusal_lines();
    assert_eq!(lines.len(), 1, "one refusal line: {lines:?}");
    let line = &lines[0];
    assert!(line.contains("stage=probe"), "{line}");
    assert!(line.contains("status=429"), "{line}");
    assert!(line.contains("server_code=rate_limit_exceeded"), "{line}");
    assert!(line.contains("retry_after=9"), "{line}");
    assert!(line.contains("active=3"), "{line}");
    assert!(line.contains("queued=12"), "{line}");
    assert!(!line.contains("secret description"), "{line}");
    assert!(!line.contains("a.bin"), "{line}");

    let window = upload_diag::take_window();
    assert_eq!(window.refusals, 1);

    // OSS 503 refusal with XML <Code> and Retry-After flows through UploadStage too.
    let oss_http = Arc::new(ScriptedOssHttp(Mutex::new(VecDeque::from([
        OssHttpResponse {
            status: 503,
            headers: vec![("Retry-After".to_owned(), "4".to_owned())],
            body: b"<Error><Code>SlowDown</Code></Error>".to_vec(),
        },
    ]))));
    let storage = Arc::new(OssObjectStorage::new(oss_http));
    let api_ok = common::Fake::make(vec![Ok(common::resp(
        200,
        probe_resumable_body("task-oss"),
    ))]);
    let (_delays, sleeper) = common::clocked();
    let (handles, _) = tcommon::counter_handles();
    let up =
        mypikpak_provider_pikpak::PikPakUpload::with_sleeper(api_ok, storage, handles, sleeper);
    let tgt = target("");
    let op = mypikpak_domain::transfers::OperationId("op-oss-503".to_owned());
    use mypikpak_core::transfers::ports::UploadRemote;
    up.probe_instant(&tcommon::account(), &tcommon::write(&op, &tgt, 3))
        .await
        .unwrap();
    let put_err = up
        .upload_whole(
            &tcommon::account(),
            &tcommon::write(&op, &tgt, 3),
            vec![1, 2, 3],
        )
        .await
        .unwrap_err();
    assert_eq!(put_err, DomainError::NetworkFailed);
    let oss_lines = upload_diag::drain_refusal_lines();
    assert_eq!(oss_lines.len(), 1, "one OSS refusal line: {oss_lines:?}");
    assert!(oss_lines[0].contains("stage=put"), "{}", oss_lines[0]);
    assert!(oss_lines[0].contains("status=503"), "{}", oss_lines[0]);
    assert!(
        oss_lines[0].contains("server_code=SlowDown"),
        "{}",
        oss_lines[0]
    );
    assert!(oss_lines[0].contains("retry_after=4"), "{}", oss_lines[0]);
    assert!(oss_lines[0].contains("active=3"), "{}", oss_lines[0]);
    assert!(oss_lines[0].contains("queued=12"), "{}", oss_lines[0]);

    set_upload_open_counts_for_test(0, 0);
}

#[tokio::test]
async fn lup_b04_open_over_200_suppresses_fast_ok_lines_but_keeps_failures_and_counts() {
    let _serial = global_lock().await;
    upload_diag::reset_for_test();
    let _ = api_diag::drain();
    set_upload_open_counts_for_test(200, 1);

    // Fast successful probe with 201 open uploads must not enter api_diag ring.
    let h_ok = harness(vec![probe_resumable_body("task-fast")]);
    probe(&h_ok, "op-fast", &target(""), 3).await.unwrap();
    let ok_lines: Vec<String> = api_diag::drain()
        .into_iter()
        .filter(|line| line.starts_with("[upload] stage="))
        .collect();
    assert!(
        ok_lines.is_empty(),
        "fast ok line must be suppressed when open > 200: {ok_lines:?}"
    );
    let window = upload_diag::take_window();
    assert_eq!(
        window.stages.probe.count, 1,
        "summary accumulator still counts suppressed per-file stages"
    );

    // A failed step with 201 open uploads still emits its per-file line.
    let api_fail = common::Fake::make(vec![Ok(common::resp(
        400,
        serde_json::json!({ "error": "file_name_invalid" }),
    ))]);
    let h_fail = tcommon::harness_with_api(api_fail, tcommon::ObjectFake::new());
    let _ = tcommon::plan_err(probe(&h_fail, "op-fail", &target(""), 100).await);
    let fail_lines: Vec<String> = api_diag::drain()
        .into_iter()
        .filter(|line| line.starts_with("[upload] stage=probe"))
        .collect();
    assert_eq!(
        fail_lines.len(),
        1,
        "failed step must still emit per-file line when open > 200: {fail_lines:?}"
    );
    assert!(fail_lines[0].contains("outcome=fail"), "{}", fail_lines[0]);

    set_upload_open_counts_for_test(0, 0);
}

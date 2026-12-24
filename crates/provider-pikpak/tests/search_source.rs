#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::search::SearchIndexSource;
use mypikpak_domain::{error::DomainError, session::AccountScope};
use mypikpak_provider_pikpak::{ApiRequest, ApiResponse, ApiTransport, PikPakDrive};
use serde_json::json;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

type FakeState = (Mutex<VecDeque<ApiResponse>>, Mutex<Vec<ApiRequest>>);
#[derive(Clone)]
struct Fake(Arc<FakeState>);
impl Fake {
    fn new(responses: Vec<ApiResponse>) -> Self {
        Self(Arc::new((
            Mutex::new(responses.into_iter().collect()),
            Mutex::new(Vec::new()),
        )))
    }
}
impl ApiTransport for Fake {
    fn send<'a>(
        &'a self,
        request: ApiRequest,
    ) -> mypikpak_provider_pikpak::transport::TransportFuture<'a> {
        self.0.1.lock().unwrap().push(request);
        let response = self.0.0.lock().unwrap().pop_front().unwrap();
        Box::pin(async move { Ok(response) })
    }
}
/// A server watermark in the only form the server takes back (LC-7).
const WATERMARK: &str = "2026-12-24T09:30:00.250+08:00";

fn response(files: serde_json::Value) -> ApiResponse {
    ApiResponse {
        status: 200,
        body: json!({"files":files,"next_page_token":"next","sync_time":"new"}),
    }
}

#[tokio::test]
async fn search_source_uses_full_scan_and_incremental_queries_and_preserves_trashed() {
    let fake = Fake::new(vec![
        response(json!([])),
        response(json!([])),
        response(json!([{"id":"x","name":"x","trashed":true,"parent_id":""}])),
    ]);
    let drive = PikPakDrive::with_sleeper(fake.clone(), TestSleeper);
    let scope: AccountScope = "acct".into();
    drive.list_all(&scope, None).await.unwrap();
    drive
        .list_changes_since(&scope, WATERMARK, None)
        .await
        .unwrap();
    let changes = drive
        .list_changes_since(&scope, WATERMARK, None)
        .await
        .unwrap();
    assert!(changes.items[0].trashed);
    let requests = fake.0.1.lock().unwrap();
    assert!(
        requests[0]
            .query
            .iter()
            .any(|(k, v)| k == "limit" && v == "500")
    );
    let filters = requests[1]
        .query
        .iter()
        .find(|(k, _)| k == "filters")
        .unwrap()
        .1
        .clone();
    assert_eq!(
        filters,
        r#"{"phase":{"eq":"PHASE_TYPE_COMPLETE"},"modified_time":{"gt":"2026-12-24T09:30:00.250+08:00"}}"#
    );
    assert_eq!(
        requests[0]
            .query
            .iter()
            .find(|(k, _)| k == "filters")
            .unwrap()
            .1,
        r#"{"trashed":{"eq":false},"phase":{"eq":"PHASE_TYPE_COMPLETE"}}"#
    );
    assert!(changes.items[0].parent_id.is_none());
}

struct TestSleeper;
impl mypikpak_provider_pikpak::Sleeper for TestSleeper {
    fn sleep<'a>(
        &'a self,
        _: u64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        Box::pin(async {})
    }
}

/// LC-7: the server answers any other time shape with 404
/// `file_invalid_file_filters`, so the filter always carries its form and a
/// watermark that already has it stays byte-identical.
#[tokio::test]
async fn incremental_filter_sends_every_time_in_the_server_form() {
    for (given, sent) in [
        (WATERMARK, WATERMARK),
        ("2026-12-24T01:30:00.250Z", WATERMARK),
        ("2026-12-23T20:30:00.250-05:00", WATERMARK),
        ("2026-12-24T09:30:00+08:00", "2026-12-24T09:30:00.000+08:00"),
    ] {
        let fake = Fake::new(vec![response(json!([]))]);
        let drive = PikPakDrive::with_sleeper(fake.clone(), TestSleeper);
        drive
            .list_changes_since(&"acct".into(), given, None)
            .await
            .unwrap();
        let requests = fake.0.1.lock().unwrap();
        assert_eq!(
            requests[0]
                .query
                .iter()
                .find(|(key, _)| key == "filters")
                .unwrap()
                .1,
            format!(
                r#"{{"phase":{{"eq":"PHASE_TYPE_COMPLETE"}},"modified_time":{{"gt":"{sent}"}}}}"#
            ),
            "{given}"
        );
    }
}

/// LC-7: a time nobody can read is an error, never a request.
#[tokio::test]
async fn incremental_filter_refuses_a_time_it_cannot_parse() {
    for given in ["", "sync", "a\"b", "2026-12-24"] {
        let fake = Fake::new(vec![response(json!([]))]);
        let drive = PikPakDrive::with_sleeper(fake.clone(), TestSleeper);
        let error = drive
            .list_changes_since(&"acct".into(), given, None)
            .await
            .err();
        assert_eq!(error, Some(DomainError::InvalidInput), "{given:?}");
        assert!(fake.0.1.lock().unwrap().is_empty(), "{given:?}");
    }
}

#[tokio::test]
async fn list_all_with_one_malformed_file_object_skips_it_and_returns_the_rest() {
    let fake = Fake::new(vec![response(json!([
        {"id": "ok-1", "name": "valid.mp4", "kind": "drive#file", "parent_id": ""},
        {"id": "", "name": "missing-id.mp4"},
        {"id": "ok-2", "name": "second.mkv", "kind": "drive#file", "parent_id": "dir-1"}
    ]))]);
    let drive = PikPakDrive::with_sleeper(fake, TestSleeper);
    let page = drive.list_all(&"acct".into(), None).await.unwrap();
    assert_eq!(page.skipped_entries, 1);
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[0].entry.id.0, "ok-1");
    assert_eq!(page.items[1].entry.id.0, "ok-2");
}

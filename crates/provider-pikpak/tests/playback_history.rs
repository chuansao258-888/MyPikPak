#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use mypikpak_core::playback::PlayHistoryRemote;
use mypikpak_provider_pikpak::{ApiRequest, ApiResponse, ApiTransport, PikPakPlayback, Sleeper};
use serde_json::{Value, json};

#[derive(Clone, Default)]
struct FixtureTransport {
    requests: Arc<Mutex<Vec<ApiRequest>>>,
}

impl ApiTransport for FixtureTransport {
    fn send<'a>(
        &'a self,
        request: ApiRequest,
    ) -> mypikpak_provider_pikpak::transport::TransportFuture<'a> {
        self.requests.lock().unwrap().push(request.clone());
        let body = if request.path == "/drive/v1/events" {
            json!({"events":[{
                "id":"event-fixture-1","type":"TYPE_PLAY","file_id":"file-fixture-1",
                "updated_time":"2026-12-06T00:00:00Z",
                "params":{"play_seconds":"42","play_duration":"120"},
                "reference_resource":{"id":"file-fixture-1","name":"sample.mp4","kind":"drive#file",
                    "mime_type":"video/mp4","parent_id":"folder-fixture-1","thumbnail_link":"thumb-fixture"}
            }, {"id":"event-no-file","params":{}}, {"id":"audio-fixture","file_id":"audio-fixture",
                "params":{"play_seconds":"3","play_duration":"10"},
                "reference_resource":{"id":"audio-fixture","name":"sample.mp3","kind":"drive#file","mime_type":"audio/mpeg"}}],"next_page_token":"next-fixture"})
        } else {
            json!({})
        };
        Box::pin(async move { Ok(ApiResponse { status: 200, body }) })
    }
}

struct NoWait;
impl Sleeper for NoWait {
    fn sleep<'a>(&'a self, _: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async {})
    }
}

fn playback(transport: FixtureTransport) -> PikPakPlayback<FixtureTransport, NoWait> {
    PikPakPlayback::with_sleeper_and_token_source(transport, NoWait, Arc::new(|| None))
}

#[tokio::test]
async fn hs_01_history_lists_server_play_events_without_audio() {
    let transport = FixtureTransport::default();
    let playback = playback(transport.clone());
    let page = tokio::time::timeout(
        Duration::from_secs(10),
        playback.list_play(Some("cursor-fixture")),
    )
    .await
    .expect("bounded list request")
    .expect("fixture response");
    assert_eq!(page.events.len(), 2);
    assert_eq!(page.events[0].event_id, "event-fixture-1");
    assert_eq!(page.events[0].play_seconds, 42);
    assert_eq!(page.events[0].play_duration, 120);
    assert_eq!(
        page.events[0].entry.as_ref().unwrap().entry_name,
        "sample.mp4"
    );
    assert_eq!(page.events[0].thumbnail.as_deref(), Some("thumb-fixture"));
    assert!(page.events[1].unavailable);
    assert_eq!(
        (page.events[1].play_seconds, page.events[1].play_duration),
        (0, 0)
    );
    let request = &transport.requests.lock().unwrap()[0];
    assert_eq!(request.method, "GET");
    assert_eq!(request.path, "/drive/v1/events");
    let query: Value = serde_json::from_str(
        &request
            .query
            .iter()
            .find(|(key, _)| key == "filters")
            .unwrap()
            .1,
    )
    .unwrap();
    assert_eq!(query, json!({"type":{"in":"TYPE_PLAY"}}));
    assert!(request.query.contains(&("limit".into(), "50".into())));
    assert!(
        request
            .query
            .contains(&("page_token".into(), "cursor-fixture".into()))
    );
}

#[tokio::test]
async fn evt_02_report_sends_integer_seconds_as_strings() {
    let transport = FixtureTransport::default();
    let playback = playback(transport.clone());
    tokio::time::timeout(
        Duration::from_secs(10),
        playback.report_play("file-fixture-1", 120, 42),
    )
    .await
    .expect("bounded report")
    .expect("fixture response");
    let request = &transport.requests.lock().unwrap()[0];
    assert_eq!(request.method, "POST");
    assert_eq!(request.path, "/drive/v1/events");
    assert_eq!(
        request.body.as_ref().unwrap(),
        &json!({"event":{"type":"TYPE_PLAY","file_id":"file-fixture-1","params":{"play_duration":"120","play_seconds":"42"}}})
    );
}

#[tokio::test]
async fn evt_03_delete_and_clear_use_confirmed_payloads() {
    let transport = FixtureTransport::default();
    let playback = playback(transport.clone());
    tokio::time::timeout(
        Duration::from_secs(10),
        playback.delete_play(&["event-fixture-1".into()]),
    )
    .await
    .expect("bounded delete")
    .expect("fixture response");
    tokio::time::timeout(Duration::from_secs(10), playback.clear_play())
        .await
        .expect("bounded clear")
        .expect("fixture response");
    let requests = transport.requests.lock().unwrap();
    assert_eq!(requests[0].path, "/drive/v1/events:delete");
    assert_eq!(
        requests[0].body.as_ref().unwrap(),
        &json!({"ids":["event-fixture-1"]})
    );
    assert_eq!(requests[1].path, "/drive/v1/events:clear");
    assert_eq!(
        requests[1].body.as_ref().unwrap(),
        &json!({"types":["TYPE_PLAY"]})
    );
}

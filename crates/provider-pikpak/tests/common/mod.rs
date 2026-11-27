#![allow(dead_code)]

use mypikpak_provider_pikpak::{
    ApiRequest, ApiResponse, ApiTransport, PikPakDrive, Sleeper, TransportError,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};

struct FakeState {
    responses: Mutex<VecDeque<Result<ApiResponse, TransportError>>>,
    requests: Mutex<Vec<ApiRequest>>,
}

#[derive(Clone)]
pub struct Fake(Arc<FakeState>);

impl Fake {
    pub fn make(responses: Vec<Result<ApiResponse, TransportError>>) -> Self {
        Self(Arc::new(FakeState {
            responses: Mutex::new(responses.into_iter().collect()),
            requests: Mutex::new(Vec::new()),
        }))
    }
    pub fn ok(responses: Vec<ApiResponse>) -> Self {
        Self::make(responses.into_iter().map(Ok).collect())
    }
    pub fn requests(&self) -> Vec<ApiRequest> {
        self.0.requests.lock().unwrap().clone()
    }
    pub fn count(&self) -> usize {
        self.0.requests.lock().unwrap().len()
    }
}

impl ApiTransport for Fake {
    fn send<'a>(
        &'a self,
        request: ApiRequest,
    ) -> mypikpak_provider_pikpak::transport::TransportFuture<'a> {
        self.0.requests.lock().unwrap().push(request);
        let response = self
            .0
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .expect("fake transport scripted to exhaustion");
        Box::pin(async move { response })
    }
}

pub struct Clock(pub Arc<Mutex<Vec<u64>>>);

impl Sleeper for Clock {
    fn sleep<'a>(&'a self, millis: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        self.0.lock().unwrap().push(millis);
        Box::pin(async {})
    }
}

pub fn clocked() -> (Arc<Mutex<Vec<u64>>>, Clock) {
    let shared = Arc::new(Mutex::new(Vec::new()));
    (shared.clone(), Clock(shared))
}

pub fn drive(fake: Fake) -> (PikPakDrive<Fake, Clock>, Arc<Mutex<Vec<u64>>>) {
    let (delays, clock) = clocked();
    (PikPakDrive::with_sleeper(fake, clock), delays)
}

#[allow(dead_code)]
pub fn drive_with_offset(
    fake: Fake,
    offset_secs: i32,
) -> (PikPakDrive<Fake, Clock>, Arc<Mutex<Vec<u64>>>) {
    struct FixedOffset(i32);
    impl mypikpak_provider_pikpak::LocalOffset for FixedOffset {
        fn offset_secs(&self, _date: mypikpak_domain::time::CalendarDate) -> i32 {
            self.0
        }
    }
    let (delays, sleeper) = clocked();
    (
        PikPakDrive::with_sleeper(fake, sleeper)
            .with_local_offset(Arc::new(FixedOffset(offset_secs))),
        delays,
    )
}

#[allow(dead_code)]
pub fn drive_with_clock_and_offset(
    fake: Fake,
    now_secs: u64,
    offset_secs: i32,
) -> (PikPakDrive<Fake, Clock>, Arc<Mutex<Vec<u64>>>) {
    struct FixedClock(u64);
    impl mypikpak_provider_pikpak::auth::ClockSec for FixedClock {
        fn now_secs(&self) -> u64 {
            self.0
        }
    }
    struct FixedOffset(i32);
    impl mypikpak_provider_pikpak::LocalOffset for FixedOffset {
        fn offset_secs(&self, _date: mypikpak_domain::time::CalendarDate) -> i32 {
            self.0
        }
    }
    let (delays, sleeper) = clocked();
    (
        PikPakDrive::with_sleeper_and_clock(fake, sleeper, Arc::new(FixedClock(now_secs)))
            .with_local_offset(Arc::new(FixedOffset(offset_secs))),
        delays,
    )
}

pub fn resp(status: u16, body: Value) -> ApiResponse {
    ApiResponse { status, body }
}

/// PK-008: no test may hang — every adapter call runs under a hard timeout.
pub async fn timed<T>(future: impl std::future::Future<Output = T>) -> T {
    match tokio::time::timeout(std::time::Duration::from_secs(5), future).await {
        Ok(value) => value,
        Err(_) => panic!("provider call did not finish within 5 s"),
    }
}

pub fn task(phase: &str) -> ApiResponse {
    resp(
        200,
        json!({
            "id": "task-1",
            "type": "offline",
            "phase": phase,
            "progress": 50,
            "file_id": "f-1",
            "message": "synthetic",
            "params": {"url": "https://synthetic.example/link?token=secret-token"}
        }),
    )
}

pub fn task_batch(task_id: &str) -> ApiResponse {
    resp(200, json!({ "task_id": task_id }))
}

pub fn query_value<'a>(request: &'a ApiRequest, key: &str) -> Option<&'a str> {
    request
        .query
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

pub fn ids(count: u32, prefix: &str) -> Vec<mypikpak_domain::drive::EntryId> {
    (0..count)
        .map(|index| mypikpak_domain::drive::EntryId(format!("{prefix}{index}")))
        .collect()
}

pub fn share_ids(count: usize, prefix: &str) -> Vec<mypikpak_domain::share::ShareId> {
    (0..count)
        .map(|index| mypikpak_domain::share::ShareId(format!("{prefix}{index}")))
        .collect()
}

/// Synthetic SHR-03 list row (shapes from `specs/providers/pikpak/api.md`;
/// no real values, numeric fields are strings).
pub fn share_row(id: &str) -> Value {
    json!({
        "share_id": id,
        "share_status": "OK",
        "share_url": format!("https://mypikpak.com/s/{id}"),
        "pass_code": "",
        "title": format!("share-{id}"),
        "file_num": "2",
        "file_size": "2048",
        "view_count": "7",
        "restore_count": "3",
        "follow_count": "1",
        "create_time": "2026-11-01T00:00:00Z",
        "expiration_at": "2026-12-01T00:00:00Z",
        "expiration_days": "30",
        "expiration_left_seconds": "86400",
        "user_info": {"user_id": "u1", "nickname": "synthetic"}
    })
}

pub fn share_list_body(rows: Vec<Value>, next: &str) -> ApiResponse {
    resp(200, json!({"data": rows, "next_page_token": next}))
}

pub fn share_open(status: &str, files: Vec<Value>, next: &str) -> ApiResponse {
    share_open_with(status, files, next, None)
}

pub fn share_open_with(
    status: &str,
    files: Vec<Value>,
    next: &str,
    pass_code_token: Option<&str>,
) -> ApiResponse {
    resp(
        200,
        json!({
            "share_status": status,
            "share_status_text": "synthetic",
            "title": "synthetic-title",
            "files": files,
            "next_page_token": next,
            "pass_code_token": pass_code_token.unwrap_or("")
        }),
    )
}

pub fn shared_file(id: &str, name: &str, kind: &str, size: &str) -> Value {
    json!({
        "id": id, "name": name, "kind": kind, "size": size,
        "parent_id": "", "mime_type": "application/octet-stream",
        "created_time": "2026-11-01T00:00:00Z"
    })
}

pub mod p6;

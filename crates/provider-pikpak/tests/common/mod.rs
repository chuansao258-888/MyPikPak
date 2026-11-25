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

pub fn resp(status: u16, body: Value) -> ApiResponse {
    ApiResponse { status, body }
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

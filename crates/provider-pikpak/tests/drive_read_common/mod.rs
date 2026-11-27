use mypikpak_provider_pikpak::{ApiRequest, ApiResponse, ApiTransport, Sleeper, TransportError};
use serde_json::json;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

pub struct Fake {
    pub responses: Mutex<VecDeque<Result<ApiResponse, TransportError>>>,
    pub requests: Mutex<Vec<ApiRequest>>,
}

#[derive(Clone)]
pub struct SharedFake(pub Arc<Fake>);

impl Fake {
    pub fn make(responses: Vec<ApiResponse>) -> SharedFake {
        SharedFake(Arc::new(Self {
            responses: Mutex::new(responses.into_iter().map(Ok).collect()),
            requests: Mutex::new(Vec::new()),
        }))
    }
}

impl ApiTransport for SharedFake {
    fn send<'a>(
        &'a self,
        request: ApiRequest,
    ) -> mypikpak_provider_pikpak::transport::TransportFuture<'a> {
        self.0.requests.lock().unwrap().push(request);
        let response = self.0.responses.lock().unwrap().pop_front().unwrap();
        Box::pin(async move { response })
    }
}

pub struct Clock(pub Arc<Mutex<Vec<u64>>>);

impl Sleeper for Clock {
    fn sleep<'a>(
        &'a self,
        millis: u64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        self.0.lock().unwrap().push(millis);
        Box::pin(async {})
    }
}

pub fn file(id: &str, name: &str, size: serde_json::Value) -> serde_json::Value {
    json!({
        "id": id,
        "name": name,
        "kind": "drive#file",
        "mime_type": "text/plain",
        "size": size,
        "modified_time": "2026-01-01T00:00:00Z",
        "tags": [{"type": "STAR"}]
    })
}

pub fn page(files: Vec<serde_json::Value>, next: Option<&str>) -> ApiResponse {
    ApiResponse {
        status: 200,
        body: json!({"files": files, "next_page_token": next, "sync_time": "watermark"}),
    }
}

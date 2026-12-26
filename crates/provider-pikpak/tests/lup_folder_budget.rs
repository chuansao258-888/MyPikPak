#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! LUP-B18/F16: the real provider's request budget for one 800-file folder.
//! A stateful fake server counts every API request (a PUT to the object
//! storage does not count): one create + one poll per file, directories
//! resolved once and listed at 500 per page, no receipt or target-label read.

mod common;
mod tcommon;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use common::clocked;
use mypikpak_core::transfers::ports::{UploadPlan, UploadRemote, UploadTarget, UploadWrite};
use mypikpak_domain::transfers::OperationId;
use mypikpak_provider_pikpak::{
    PikPakUpload,
    transport::{ApiRequest, ApiResponse, ApiTransport, TransportFuture},
};
use serde_json::{Value, json};
use tcommon::{
    ObjectFake, bytes, counter_handles, file_row, folder_body, page_body, probe_resumable_body,
    upload_task_body,
};

#[derive(Default)]
struct ServerState {
    folder_created: bool,
    files: Vec<(String, String)>,
    tasks: HashMap<String, String>,
    next_id: usize,
}

/// A minimal PikPak drive: a root that gains one `pics` folder, 800 files
/// created into it, a COMPLETE task poll per file, and 500-row list pages.
struct JobServer {
    state: Mutex<ServerState>,
    requests: Mutex<Vec<ApiRequest>>,
}

impl JobServer {
    fn new() -> Self {
        Self {
            state: Mutex::new(ServerState::default()),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn handle(&self, request: &ApiRequest) -> ApiResponse {
        let mut state = self.state.lock().unwrap();
        let query = |key: &str| {
            request
                .query
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
        };
        let body = if request.method == "GET" && request.path == "/drive/v1/files" {
            let parent = query("parent_id").unwrap_or_default();
            if parent == "folder-pics" {
                let offset = query("page_token")
                    .and_then(|token| token.strip_prefix("pics-").map(str::to_string))
                    .and_then(|tail| tail.parse::<usize>().ok())
                    .unwrap_or(0);
                let limit = query("limit")
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(500);
                let end = (offset + limit).min(state.files.len());
                let rows: Vec<Value> = state.files[offset..end]
                    .iter()
                    .map(|(id, name)| file_row(id, name))
                    .collect();
                let next = if end < state.files.len() {
                    format!("pics-{end}")
                } else {
                    String::new()
                };
                page_body(rows, &next)
            } else {
                let offset = query("page_token")
                    .and_then(|token| {
                        token
                            .strip_prefix("root-")
                            .and_then(|s| s.parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                let limit = query("limit")
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap();
                let mut rows: Vec<_> = (0..301)
                    .map(|i| {
                        let sibling = format!("sibling-{i}");
                        folder_body(&sibling, &sibling)
                    })
                    .collect();
                if state.folder_created {
                    rows.push(folder_body("folder-pics", "pics"));
                }
                let end = (offset + limit).min(rows.len());
                let next = if end < rows.len() {
                    format!("root-{end}")
                } else {
                    String::new()
                };
                page_body(rows.drain(offset..end).collect(), &next)
            }
        } else if request.method == "GET" && request.path == "/drive/v1/tasks" {
            let task = request.segments.first().cloned().unwrap_or_default();
            let file_id = state.tasks.get(&task).cloned().unwrap_or_default();
            upload_task_body("PHASE_TYPE_COMPLETE", &file_id)
        } else if request.method == "POST" && request.path == "/drive/v1/files" {
            let kind = request
                .body
                .as_ref()
                .and_then(|body| body.get("kind"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if kind == "drive#folder" {
                state.folder_created = true;
                json!({ "file": folder_body("folder-pics", "pics") })
            } else {
                state.next_id += 1;
                let id = state.next_id;
                let file_id = format!("f-{id}");
                let task_id = format!("task-{id}");
                let name = request
                    .body
                    .as_ref()
                    .and_then(|body| body.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("a.bin")
                    .to_string();
                state.tasks.insert(task_id.clone(), file_id.clone());
                state.files.push((file_id, name));
                probe_resumable_body(&task_id)
            }
        } else {
            json!({})
        };
        ApiResponse { status: 200, body }
    }

    fn requests(&self) -> Vec<ApiRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl ApiTransport for JobServer {
    fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a> {
        Box::pin(async move {
            let response = self.handle(&request);
            self.requests.lock().unwrap().push(request);
            Ok(response)
        })
    }
}

#[tokio::test]
async fn lup_b2_25_f16_800_files_stay_within_the_api_request_budget() {
    let server = Arc::new(JobServer::new());
    let object = ObjectFake::new();
    let (_delays, sleeper) = clocked();
    let (handles, _counter) = counter_handles();
    let up = PikPakUpload::with_sleeper(server.clone(), Arc::new(object.clone()), handles, sleeper);
    let account = tcommon::account();

    // B14 pre-list before the first file: the folder does not exist yet.
    let pre = up.list_upload_target(&account, None, "pics").await.unwrap();
    assert!(pre.is_none());

    for index in 0..800_usize {
        let operation = OperationId(format!("upload-job-op-{index}"));
        let target = UploadTarget {
            folder: None,
            folder_group: "group-1".to_owned(),
            relative_dir: "pics".to_owned(),
            name: format!("img-{index:05}.jpg"),
        };
        let write = UploadWrite {
            operation: &operation,
            target: &target,
            size: 6,
            hash: "hash-1",
        };
        let plan = up.probe_instant(&account, &write).await.unwrap();
        assert!(matches!(plan, UploadPlan::Whole));
        let receipt = up.upload_whole(&account, &write, bytes(6)).await.unwrap();
        // F16/B18: the receipt is synthesized from the requested name, no GET.
        assert_eq!(receipt.final_name, format!("img-{index:05}.jpg"));
    }

    // B18 end check: the directory is resolved from the cache and listed once.
    let listing = up
        .list_upload_target(&account, None, "pics")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(listing.entries.len(), 800);
    // LIB-B68: the same list names its folder, so the index needs no second one.
    assert!(listing.folder.is_some());

    let requests = server.requests();
    let mut lists = 0;
    let expected_limit = mypikpak_domain::limits::API_PAGE_SCAN_ITEMS.to_string();
    for request in requests
        .iter()
        .filter(|r| r.method == "GET" && r.path == "/drive/v1/files" && r.segments.is_empty())
    {
        assert!(
            request
                .query
                .iter()
                .any(|(key, value)| key == "limit" && value == &expected_limit)
        );
        lists += 1;
    }
    assert!(requests.len() <= 1700, "api requests {}", requests.len());
    assert!(lists <= 6, "list requests {lists}");
    // No receipt or target-label read: every files GET is a parent list, never
    // an entry GET by id (which would carry a path segment).
    assert!(
        requests
            .iter()
            .all(|request| request.path != "/drive/v1/files" || request.segments.is_empty()),
        "a job file reads no entry by id"
    );
    // One object-storage PUT per file (not counted against the API budget).
    let puts = object
        .events()
        .iter()
        .filter(|event| matches!(event, tcommon::ObjectEvent::Put { .. }))
        .count();
    assert_eq!(puts, 800);
}

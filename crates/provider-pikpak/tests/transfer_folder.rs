#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod tcommon;

use common::{clocked, timed};
use mypikpak_core::transfers::ports::{UploadPlan, UploadRemote, UploadTarget, UploadWrite};
use mypikpak_domain::{error::DomainError, transfers::OperationId};
use mypikpak_provider_pikpak::{
    ApiRequest, ApiResponse, ApiTransport, PikPakUpload, TransportError,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};
use tcommon::{ObjectFake, counter_handles, probe_resumable_body};

/// Stateful drive stub for `relative_dir`: lists answer from the live
/// tree, folder creates insert into it, file creates record the probe.
struct RouterState {
    children: HashMap<String, Vec<(String, String)>>,
    next_id: u32,
    folder_posts: Vec<(String, String)>,
    file_parents: Vec<String>,
    list_count: usize,
    fail_next_folder_post: bool,
    /// Whether an ambiguous (5xx) folder create really took effect on
    /// the server side.
    fail_folder_post_lands: bool,
}

impl Default for RouterState {
    fn default() -> Self {
        Self {
            children: HashMap::new(),
            next_id: 0,
            folder_posts: Vec::new(),
            file_parents: Vec::new(),
            list_count: 0,
            fail_next_folder_post: false,
            fail_folder_post_lands: true,
        }
    }
}

#[derive(Clone, Default)]
struct Router(Arc<Mutex<RouterState>>);

impl Router {
    fn with_folder(parent: &str, name: &str, id: &str) -> Self {
        let router = Router::default();
        router
            .0
            .lock()
            .unwrap()
            .children
            .entry(parent.to_owned())
            .or_default()
            .push((name.to_owned(), id.to_owned()));
        router
    }
}

impl ApiTransport for Router {
    fn send<'a>(
        &'a self,
        request: ApiRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ApiResponse, TransportError>> + Send + 'a>> {
        let mut state = self.0.lock().unwrap();
        let response = match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/drive/v1/files") if request.segments.is_empty() => {
                state.list_count += 1;
                let parent = request
                    .query
                    .iter()
                    .find(|(key, _)| key == "parent_id")
                    .map(|(_, value)| value.clone())
                    .unwrap_or_default();
                let rows: Vec<Value> = state
                    .children
                    .get(&parent)
                    .map(|rows| {
                        rows.iter()
                            .map(|(name, id)| {
                                json!({
                                    "id": id, "kind": "drive#folder", "name": name,
                                    "phase": "PHASE_TYPE_COMPLETE"
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                // Yield once so concurrent same-group resolutions really
                // interleave inside the list call (current-thread test
                // runtime), proving the per-path lock, not just the cache.
                ApiResponse {
                    status: 200,
                    body: json!({"files": rows, "next_page_token": ""}),
                }
            }
            ("POST", "/drive/v1/files") => {
                let body = request.body.clone().unwrap_or(Value::Null);
                match body.get("kind").and_then(Value::as_str) {
                    Some("drive#folder") => {
                        let name = body
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        let parent = body
                            .get("parent_id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        state.folder_posts.push((name.clone(), parent.clone()));
                        let id = format!("s{}", state.next_id);
                        state.next_id += 1;
                        let failed = state.fail_next_folder_post;
                        state.fail_next_folder_post = false;
                        let landed = !failed || state.fail_folder_post_lands;
                        if landed {
                            state
                                .children
                                .entry(parent)
                                .or_default()
                                .push((name.clone(), id.clone()));
                        }
                        if failed {
                            ApiResponse {
                                status: 500,
                                body: json!({"error": "internal", "error_code": 13}),
                            }
                        } else {
                            ApiResponse {
                                status: 200,
                                body: json!({
                                    "upload_type": "UPLOAD_TYPE_RESUMABLE",
                                    "file": {"id": id, "kind": "drive#folder", "name": name,
                                            "phase": "PHASE_TYPE_COMPLETE"}
                                }),
                            }
                        }
                    }
                    _ => {
                        state.file_parents.push(
                            body.get("parent_id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                        );
                        ApiResponse {
                            status: 200,
                            body: probe_resumable_body("task-up"),
                        }
                    }
                }
            }
            _ => ApiResponse {
                status: 404,
                body: json!({"error": "not_found"}),
            },
        };
        let yielded = request.method == "GET" && request.path == "/drive/v1/files";
        drop(state);
        if yielded {
            Box::pin(async move {
                tokio::task::yield_now().await;
                Ok(response)
            })
        } else {
            Box::pin(async move { Ok(response) })
        }
    }
}

fn upload(router: Router) -> PikPakUpload<Router, ObjectFake, common::Clock> {
    let (_delays, sleeper) = clocked();
    let (handles, _counter) = counter_handles();
    PikPakUpload::with_sleeper(router, Arc::new(ObjectFake::new()), handles, sleeper)
}

async fn probe(
    up: &PikPakUpload<Router, ObjectFake, common::Clock>,
    operation: &str,
    group: &str,
    relative_dir: &str,
) -> Result<UploadPlan, DomainError> {
    let operation = OperationId(operation.to_owned());
    let target = UploadTarget {
        folder: None,
        folder_group: group.to_owned(),
        relative_dir: relative_dir.to_owned(),
        name: "a.bin".to_owned(),
    };
    timed(up.probe_instant(
        &"acct".to_owned(),
        &UploadWrite {
            operation: &operation,
            target: &target,
            size: 100,
            hash: "hash-1",
        },
    ))
    .await
}

#[tokio::test]
async fn relative_dir_reuses_existing_folder() {
    // PV-27: an exact-name folder child is reused, never created.
    let router = Router::with_folder("", "sub", "s1");
    let up = upload(router.clone());
    let plan = probe(&up, "op-1", "group-1", "sub").await.unwrap();
    assert!(matches!(plan, UploadPlan::Whole));
    {
        let state = router.0.lock().unwrap();
        assert!(
            state.folder_posts.is_empty(),
            "existing folder must not be re-created"
        );
        assert_eq!(state.file_parents, vec!["s1".to_owned()]);
        assert_eq!(state.list_count, 1);
    }
    // Same group again: the bounded cache answers without a second list.
    probe(&up, "op-2", "group-1", "sub").await.unwrap();
    let state = router.0.lock().unwrap();
    assert_eq!(
        state.list_count, 1,
        "PV-27: the group+path cache is consulted first"
    );
    assert_eq!(state.file_parents, vec!["s1".to_owned(), "s1".to_owned()]);
}

#[tokio::test]
async fn relative_dir_creates_missing_segments_once_for_concurrent_files() {
    // PV-27: concurrent same-group uploads share each segment exactly
    // once thanks to the per-path async lock.
    let router = Router::default();
    let up = upload(router.clone());
    let (first, second) = tokio::join!(
        probe(&up, "op-1", "group-1", "a/b"),
        probe(&up, "op-2", "group-1", "a/b")
    );
    assert!(first.is_ok() && second.is_ok());
    let state = router.0.lock().unwrap();
    let names: Vec<&str> = state
        .folder_posts
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        names,
        vec!["a", "b"],
        "each missing segment is created exactly once"
    );
    assert_eq!(
        state.file_parents,
        vec!["s1".to_owned(), "s1".to_owned()],
        "both files land in the shared segment chain"
    );
}

#[tokio::test]
async fn relative_dir_ambiguous_create_is_relisted_not_recreated() {
    // PV-27: a 5xx on the folder create is ambiguous; the adapter
    // settles it by re-listing, never by a second create.
    let router = Router::default();
    router.0.lock().unwrap().fail_next_folder_post = true;
    let up = upload(router.clone());
    let plan = probe(&up, "op-1", "group-1", "a").await.unwrap();
    assert!(matches!(plan, UploadPlan::Whole));
    let state = router.0.lock().unwrap();
    assert_eq!(
        state.folder_posts.len(),
        1,
        "the ambiguous create is never replayed"
    );
    assert_eq!(
        state.list_count, 2,
        "PV-27: the create result is confirmed by a re-list"
    );
    assert_eq!(state.file_parents, vec!["s0".to_owned()]);
}

#[tokio::test]
async fn folder_cache_is_bounded() {
    // PV-27: the `folder_group + path` cache caps at 1024 entries.
    let router = Router::default();
    let up = upload(router.clone());
    for index in 0..1_025 {
        let plan = probe(&up, &format!("op-{index}"), "group-1", &format!("p{index}"))
            .await
            .unwrap();
        assert!(matches!(plan, UploadPlan::Whole));
    }
    assert_eq!(up.folder_cache_len(), 1_024);
    let state = router.0.lock().unwrap();
    assert_eq!(state.folder_posts.len(), 1_025, "each path resolved once");
}

#[tokio::test]
async fn relative_dir_unconfirmed_create_is_outcome_unknown() {
    // PV-30: an ambiguous folder create that the re-list cannot confirm
    // must surface as the ambiguous outcome the transfer engine knows,
    // once, without a second create and without the file write.
    let router = Router::default();
    {
        let mut state = router.0.lock().unwrap();
        state.fail_next_folder_post = true;
        state.fail_folder_post_lands = false;
    }
    let up = upload(router.clone());
    let error = tcommon::plan_err(probe(&up, "op-1", "group-1", "a").await);
    assert_eq!(error, DomainError::OutcomeUnknown);
    let state = router.0.lock().unwrap();
    assert_eq!(
        state.folder_posts.len(),
        1,
        "the ambiguous create is not replayed"
    );
    assert_eq!(
        state.list_count, 2,
        "the create was confirmed by exactly one re-list"
    );
    assert!(
        state.file_parents.is_empty(),
        "no file write after an unconfirmed folder"
    );
}

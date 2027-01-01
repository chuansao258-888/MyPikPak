//! Cloud download tasks on the core `CloudRemote` port (CLD-01..06); the
//! port's tar methods delegate to `ops::tar`.
//!
//! Receipts are the server `task.id`; because PikPak has no idempotency key,
//! the operation -> task map (bounded, process-local) is the only evidence a
//! lost create reply can be reconciled against, so `Absent` is never claimed.

use std::sync::Mutex;

use mypikpak_core::{
    cloud::ports::{
        CloudClearRequest, CloudCreateRequest, CloudFuture, CloudListRequest, CloudListScope,
        CloudPage, CloudReceipt, CloudRemote, CloudTaskResult, ResourceStatus,
    },
    sync::lock,
};
use mypikpak_domain::{
    cloud::{
        CloudTaskId, CloudTaskKind, CloudTaskPreview, CloudTaskRecord, CloudTaskState,
        TarPackReceipt, TarPackRequest, TarTaskSnapshot,
    },
    error::DomainError,
    session::AccountScope,
    // The receipt's link is the domain secret wrapper; the transport's own
    // `SecretText` is a distinct type and only appears at the byte port.
    settings::SecretText,
    transfers::OperationId,
};
use serde_json::json;

use crate::ops::client::{Client, add_query, definite_error_code, request};
use crate::ops::operation_map::OperationTaskMap;
use crate::ops::tar::{self, TarOperationMap};
use crate::ops::task_wait;
use crate::transport::{ApiHost, ApiRequest, ApiTransport, TokioSleeper};
use crate::wire::{TaskPhase, TaskWire, decode_task, decode_task_page};

/// CLD-02 (OFFICIAL): the active list is taken as one official page.
pub const TASK_ACTIVE_PAGE_LIMIT: u32 = crate::transport::tuning::TASK_ACTIVE_PAGE_LIMIT;
/// CLD-02: completed/all listings page with the standard drive page width.
pub const TASK_PAGE_LIMIT: u32 = mypikpak_domain::limits::API_PAGE_DEFAULT_ITEMS;

/// Stable internal code for a task in `PHASE_TYPE_ERROR` (the server message
/// is server text and never travels, PV-03/PV-12).
pub const TASK_ERROR_CODE: &str = "task_error";
/// Stable internal code for `PHASE_TYPE_UNKNOW` / unrecognized phases.
pub const PHASE_UNKNOWN_CODE: &str = "phase_unknown";

pub struct PikPakCloud<T: ApiTransport> {
    client: Client<T, TokioSleeper>,
    operations: Mutex<OperationTaskMap>,
    tar_operations: Mutex<TarOperationMap>,
}

impl<T: ApiTransport> PikPakCloud<T> {
    pub fn new(transport: T) -> Self {
        Self {
            client: Client::new(transport),
            operations: Mutex::new(OperationTaskMap::default()),
            tar_operations: Mutex::default(),
        }
    }
}

impl<T: ApiTransport> std::fmt::Debug for PikPakCloud<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PikPakCloud")
            .field("mapped_operations", &lock(&self.operations).len())
            .finish()
    }
}

/// CLD-02/CLD-03 phase table (PV-02: `PHASE_TYPE_UNKNOW` and unrecognized
/// values are `OutcomeUnknown`, never a guess about progress).
fn state_of(phase: Option<TaskPhase>) -> CloudTaskState {
    match phase {
        Some(TaskPhase::Pending) => CloudTaskState::Queued,
        Some(TaskPhase::Running) => CloudTaskState::Running,
        Some(TaskPhase::Paused) => CloudTaskState::Paused,
        Some(TaskPhase::Complete) => CloudTaskState::Completed,
        Some(TaskPhase::Error) => CloudTaskState::Failed,
        Some(TaskPhase::Unknow) | Some(TaskPhase::Unknown) | None => CloudTaskState::OutcomeUnknown,
    }
}

/// `kind` is provable only from the submitted link prefix: a `magnet:` URL
/// is a magnet task; everything else the offline list carries is reported
/// as `Url` (torrent bytes never reach this port, and no wire field proves
/// a torrent task).
fn kind_of(wire: &TaskWire) -> CloudTaskKind {
    if wire
        .param_url()
        .is_some_and(|url| url.to_ascii_lowercase().starts_with("magnet:"))
    {
        CloudTaskKind::Magnet
    } else {
        CloudTaskKind::Url
    }
}

/// Wire progress is a 0..=100 number; it is clamped and scaled to the
/// core's permille unit (CLEAN-05). Malformed values read as 0.
fn progress_permille(wire: &TaskWire) -> u32 {
    wire.progress_percent()
        .map(|percent| (percent.clamp(0.0, 100.0) * 10.0).round() as u32)
        .unwrap_or(0)
}

fn record_of(wire: TaskWire) -> Option<CloudTaskRecord> {
    let task_id = wire.id()?.to_owned();
    let error_code = match wire.phase {
        // SPC-B02: a quota refusal keeps its own stable code so the row can say
        // why the task ended; any other reason stays the generic task error.
        Some(TaskPhase::Error) => Some(
            task_wait::task_failure(&wire)
                .map(definite_error_code)
                .unwrap_or(TASK_ERROR_CODE)
                .to_owned(),
        ),
        Some(TaskPhase::Unknow) | Some(TaskPhase::Unknown) | None => {
            Some(PHASE_UNKNOWN_CODE.to_owned())
        }
        _ => None,
    };
    Some(CloudTaskRecord {
        task_id: CloudTaskId(task_id),
        kind: kind_of(&wire),
        state: state_of(wire.phase),
        file_name: wire.display_name(),
        size_bytes: wire.file_size_bytes(),
        progress_permille: progress_permille(&wire),
        created_at_unix_ms: wire.created_ms(),
        error_code,
        file_id: wire.file_id,
    })
}

/// CLD-02 carries the scope's phase filter (`in` for the active phase list,
/// `eq` for the single completed phase, absent for the full history).
fn phase_filter_json(scope: CloudListScope) -> Option<String> {
    let value = scope.phase_filter()?;
    let shape = if value.contains(',') {
        json!({"phase": {"in": value}})
    } else {
        json!({"phase": {"eq": value}})
    };
    Some(shape.to_string())
}

fn tasks_query(scope: CloudListScope, cursor: Option<&str>) -> Vec<(String, String)> {
    let mut query = vec![
        ("with".to_owned(), "file_ids".to_owned()),
        ("with".to_owned(), "reference_resource".to_owned()),
        ("type".to_owned(), "offline".to_owned()),
        ("thumbnail_size".to_owned(), "SIZE_SMALL".to_owned()),
    ];
    let limit = if scope == CloudListScope::Active {
        TASK_ACTIVE_PAGE_LIMIT
    } else {
        TASK_PAGE_LIMIT
    };
    add_query(&mut query, "limit", limit.to_string());
    if let Some(filters) = phase_filter_json(scope) {
        add_query(&mut query, "filters", filters);
    }
    // The active scope is one official page (CLD-02): its cursor is ignored.
    if scope != CloudListScope::Active
        && let Some(token) = cursor
    {
        add_query(&mut query, "page_token", token);
    }
    query
}

fn list_request(scope: CloudListScope, cursor: Option<&str>) -> ApiRequest {
    ApiRequest {
        method: "GET".to_owned(),
        host: ApiHost::Drive,
        path: "/drive/v1/tasks".to_owned(),
        segments: vec![],
        query: tasks_query(scope, cursor),
        headers: vec![],
        body: None,
    }
}

fn is_bare_cid(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl<T: ApiTransport> PikPakCloud<T> {
    async fn fetch_task_wire(&self, task_id: &str) -> Result<TaskWire, DomainError> {
        let mut request = request("GET", "/drive/v1/tasks", vec![], None);
        request.push_segment(task_id);
        let response = self.client.read(request).await?;
        decode_task(&response.body).map_err(|_| DomainError::DriveInvalidResponse)
    }

    async fn create(&self, submit: CloudCreateRequest) -> Result<CloudReceipt, DomainError> {
        if submit.kind == CloudTaskKind::Torrent {
            // No torrent bytes exist on the port (upload-less grant only), so
            // the surface stays unsupported and nothing is sent.
            return Err(DomainError::UnsupportedCapability);
        }
        let Some(url) = submit
            .text
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
        else {
            return Err(DomainError::InvalidInput);
        };
        let submitted_url = if is_bare_cid(url) {
            format!("magnet:?xt=urn:btih:{url}")
        } else {
            url.to_owned()
        };
        let mut body = json!({
            "kind": "drive#file",
            "upload_type": "UPLOAD_TYPE_URL",
            "url": { "url": submitted_url },
            "params": {
                "with_thumbnail": "true",
                "from": "manual",
            },
        });
        // CLD-01: an explicit folder places the task; without one the task
        // lands in the server's DOWNLOAD folder type.
        match submit
            .target_folder_id
            .as_deref()
            .filter(|id| !id.is_empty())
        {
            Some(parent_id) => body["parent_id"] = json!(parent_id),
            None => body["folder_type"] = json!("DOWNLOAD"),
        }
        let response = self
            .client
            .send_write(request("POST", "/drive/v1/files", vec![], Some(body)))
            .await?;
        // CLD-01 also answers with the preview metadata the modal card shows
        // (`file_name`, `file_size`, `params.thumbnail_link`); every member is
        // optional, so a reply without them still admits the task.
        let task = response
            .body
            .get("task")
            .and_then(|task| decode_task(task).ok())
            .ok_or(DomainError::MutationUnknown)?;
        let preview = preview_of(&task);
        let task_id = task
            .id()
            .map(str::to_owned)
            .ok_or(DomainError::MutationUnknown)?;
        lock(&self.operations).insert(submit.operation.0.clone(), task_id.clone());
        Ok(CloudReceipt {
            task_id: CloudTaskId(task_id),
            preview,
        })
    }

    async fn list(&self, listing: CloudListRequest) -> Result<CloudPage, DomainError> {
        let response = self
            .client
            .read(list_request(listing.scope, listing.cursor.as_deref()))
            .await?;
        let page =
            decode_task_page(&response.body).map_err(|_| DomainError::DriveInvalidResponse)?;
        let next = page
            .next_page_token
            .filter(|token| !token.is_empty() && listing.scope != CloudListScope::Active);
        // PV-05: a token that repeats the request cursor is a cycling server.
        if listing.cursor.is_some() && listing.cursor == next {
            return Err(DomainError::DriveInvalidResponse);
        }
        // PV-02: an unusable row (no id) is dropped, the page survives.
        let tasks = page
            .tasks
            .unwrap_or_default()
            .into_iter()
            .filter_map(record_of)
            .collect();
        Ok(CloudPage {
            tasks,
            next_cursor: next,
        })
    }

    async fn result(&self, operation: &OperationId) -> Result<CloudTaskResult, DomainError> {
        let known = lock(&self.operations).get(&operation.0).map(str::to_owned);
        let Some(task_id) = known else {
            // No idempotency key exists server-side: an unmapped operation
            // can never be proven Absent, only Unknown.
            return Ok(CloudTaskResult::Unknown);
        };
        let wire = match self.fetch_task_wire(&task_id).await {
            Ok(wire) => wire,
            Err(_) => return Ok(CloudTaskResult::Unknown),
        };
        Ok(match wire.phase {
            // The task exists, so the create did land; only a proven ERROR
            // phase settles the submission as a (retryable) failure.
            Some(TaskPhase::Error) => CloudTaskResult::Failed { retryable: true },
            _ => CloudTaskResult::Confirmed(CloudReceipt {
                preview: preview_of(&wire),
                task_id: CloudTaskId(task_id),
            }),
        })
    }
}

/// CLIP-3b: the preview members of a CLD-01/CLD-03 task object. A blank name
/// is absent, not an empty string, and only an http(s) link is kept.
fn preview_of(task: &TaskWire) -> CloudTaskPreview {
    CloudTaskPreview {
        file_name: task
            .file_name
            .as_deref()
            .or(task.name.as_deref())
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned),
        file_size: task.file_size_bytes(),
        thumbnail_url: task
            .param_thumbnail_link()
            .map(|link| SecretText::new(link.to_owned())),
    }
}

impl<T: ApiTransport> CloudRemote for PikPakCloud<T> {
    fn create_tar_pack<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: &'a TarPackRequest,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarPackReceipt> {
        Box::pin(async move {
            let run = tar::convert(&self.client, request).await;
            if run.traceable {
                let target = (request.action, request.entry_ids.clone());
                lock(&self.tar_operations).insert(operation.0.clone(), target);
            }
            run.result
        })
    }

    fn get_tar_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarTaskSnapshot> {
        Box::pin(async move {
            // The guard is dropped before the read-back awaits.
            let known = lock(&self.tar_operations).get(&operation.0).cloned();
            Ok(match known {
                Some(target) => tar::status(&self.client, operation, &target).await,
                None => tar::untracked(operation),
            })
        })
    }

    fn create_task<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: CloudCreateRequest,
    ) -> CloudFuture<'a, CloudReceipt> {
        Box::pin(async move { self.create(request).await })
    }

    fn list_tasks<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: CloudListRequest,
    ) -> CloudFuture<'a, CloudPage> {
        Box::pin(async move { self.list(request).await })
    }

    fn get_task<'a>(
        &'a self,
        _account: &'a AccountScope,
        task: &'a CloudTaskId,
    ) -> CloudFuture<'a, CloudTaskRecord> {
        Box::pin(async move {
            let wire = match self.fetch_task_wire(&task.0).await {
                // The core port signals a missing task with `TaskNotFound`
                // (fake reference); the wire 404 code maps to that here.
                Err(DomainError::DriveNotFound) => return Err(DomainError::TaskNotFound),
                other => other?,
            };
            record_of(wire).ok_or(DomainError::DriveInvalidResponse)
        })
    }

    fn get_task_result<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, CloudTaskResult> {
        Box::pin(async move { self.result(operation).await })
    }

    fn remove_task_record<'a>(
        &'a self,
        _account: &'a AccountScope,
        task: &'a CloudTaskId,
        delete_files: bool,
    ) -> CloudFuture<'a, ()> {
        Box::pin(async move {
            // CLD-06: BUB-2c forwards the user's「同时删除云盘文件」choice;
            // `false` keeps the record-only removal. PV-17: `send_write` keeps
            // a 5xx/timeout answer ambiguous, sent once.
            let query = vec![
                (
                    "delete_files".to_owned(),
                    if delete_files { "true" } else { "false" }.to_owned(),
                ),
                ("task_ids".to_owned(), task.0.clone()),
            ];
            self.client
                .send_write(request("DELETE", "/drive/v1/tasks", query, None))
                .await
                .map(|_| ())
        })
    }

    fn clear_tasks<'a>(
        &'a self,
        _account: &'a AccountScope,
        clear: CloudClearRequest,
    ) -> CloudFuture<'a, u32> {
        Box::pin(async move {
            // CLD-07: `{ type: "offline", phases, client_id: "", delete_files }`
            // — the official client always sends an empty `client_id`. The
            // server answers `200 {}` with no count, so the cleared total the
            // port reports is the phase set it covered, never an invented one.
            let body = json!({
                "type": "offline",
                "phases": clear.scope.phases(),
                "client_id": "",
                "delete_files": clear.delete_files,
            });
            self.client
                .send_write(request("POST", "/drive/v1/tasks:clear", vec![], Some(body)))
                .await
                .map(|_| clear.scope.phases().len() as u32)
        })
    }

    /// CLD-09: `GET /drive/v1/resource/status?url=` — the read path retries
    /// like any other read; `OK`/`LIMITED`/`ERROR` are the official values and
    /// everything else is `Other` (R4).
    fn resource_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        link: &'a str,
    ) -> CloudFuture<'a, ResourceStatus> {
        Box::pin(async move {
            let mut query = Vec::new();
            add_query(&mut query, "url", link);
            let response = self
                .client
                .read(request("GET", "/drive/v1/resource/status", query, None))
                .await?;
            Ok(match response.body["status"].as_str() {
                Some("OK") => ResourceStatus::Ok,
                Some("LIMITED") => ResourceStatus::Limited,
                Some("ERROR") => ResourceStatus::Error,
                _ => ResourceStatus::Other,
            })
        })
    }
}

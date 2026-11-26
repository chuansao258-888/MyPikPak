// Diagnostic transport of the archive live_check mode. Output uses only fixed
// labels, numeric HTTP status / error_code and row counts: never ids, tokens,
// passwords or raw response values.

use std::sync::Arc;

use mypikpak_provider_pikpak::{
    ApiHost, ApiRequest, ApiResponse, ApiTransport, transport::TransportFuture,
};
use serde_json::Value;

use super::super::upload::{field_kind, phase_label};
use super::super::verdict;

const FILES_PATH: &str = "/drive/v1/files";
const TOKEN_HEADER: &str = "x-global-file-token";

#[derive(Clone, Copy)]
enum RouteKind {
    Decompress,
    ChainTask,
    DecompressSubmit,
    FileDetail,
    ChainChildren,
    BatchCopy,
    TaskList,
}

impl RouteKind {
    fn of(request: &ApiRequest) -> Option<Self> {
        if request.host != ApiHost::Drive {
            return None;
        }
        let segments = request.segments.len();
        match (request.method.as_str(), request.path.as_str(), segments) {
            ("GET", "/decompress/v1/progress", 0) => Some(Self::Decompress),
            ("GET", "/drive/v1/tasks", 1) => Some(Self::ChainTask),
            ("GET", "/drive/v1/tasks", 0) => Some(Self::TaskList),
            ("POST", "/decompress/v1/decompress", 0) => Some(Self::DecompressSubmit),
            ("POST", "/drive/v1/files:batchCopy", 0) => Some(Self::BatchCopy),
            ("GET", FILES_PATH, 1) if request.query.is_empty() => Some(Self::FileDetail),
            ("GET", FILES_PATH, 0) if has_token_header(request) => Some(Self::ChainChildren),
            _ => None,
        }
    }

    fn stage(self) -> &'static str {
        match self {
            Self::Decompress | Self::ChainTask => "diag.archive.status.route",
            Self::DecompressSubmit => "diag.archive.submit.route",
            Self::FileDetail => "diag.archive.detail.route",
            Self::ChainChildren => "diag.archive.b3.route",
            Self::BatchCopy => "diag.archive.batch_copy.route",
            Self::TaskList => "diag.archive.task_list.route",
        }
    }
}

fn has_token_header(request: &ApiRequest) -> bool {
    request.headers.iter().any(|(key, _)| key == TOKEN_HEADER)
}

/// Scoped diagnostics for the ARC-02 submit, the archive status polling and
/// task list routes, the plain routing read `GET /drive/v1/files/{id}`, the
/// ARC-B3 chain reads and ARC-B5. Every response is returned unchanged.
pub(super) struct ArchiveDiagTransport<T> {
    inner: Arc<T>,
}

impl<T> ArchiveDiagTransport<T> {
    pub(super) fn new(inner: Arc<T>) -> Self {
        Self { inner }
    }
}

impl<T: ApiTransport> ApiTransport for ArchiveDiagTransport<T> {
    fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a> {
        let Some(kind) = RouteKind::of(&request) else {
            return self.inner.send(request);
        };
        let response = self.inner.send(request);
        Box::pin(async move {
            let result = response.await;
            match &result {
                Ok(response) => print_route_diagnostics(kind, response),
                Err(_) => verdict(kind.stage(), "no-response"),
            }
            result
        })
    }
}

fn array_count(value: Option<&Value>) -> String {
    match value.and_then(Value::as_array) {
        Some(rows) => rows.len().to_string(),
        None => field_kind(value).to_owned(),
    }
}

fn error_name(value: Option<&Value>) -> &'static str {
    match value.and_then(Value::as_str) {
        Some("file_invalid_file_filters") => "file_invalid_file_filters",
        Some("invalid_argument") => "invalid_argument",
        Some("global_file_token_invalid") => "global_file_token_invalid",
        Some("unzip_password_required") => "unzip_password_required",
        Some("forbidden") => "forbidden",
        Some(_) => "other-string",
        None => field_kind(value),
    }
}

/// `status=N error=<allowlisted> error_code=<number or field kind>`.
fn status_and_error(response: &ApiResponse) -> String {
    let code = response.body.get("error_code");
    let code = match code {
        Some(Value::Number(number)) => number.to_string(),
        other => field_kind(other).to_owned(),
    };
    format!(
        "status={} error={} error_code={code}",
        response.status,
        error_name(response.body.get("error"))
    )
}

fn print_route_diagnostics(kind: RouteKind, response: &ApiResponse) {
    let body = &response.body;
    let phase = phase_label(body.get("phase"));
    let file_id = field_kind(body.get("file_id"));
    let label = match kind {
        RouteKind::Decompress => format!(
            "route=decompress status={} phase={phase} file_id={file_id}",
            response.status
        ),
        RouteKind::ChainTask => {
            let params_file_ids =
                field_kind(body.get("params").and_then(|params| params.get("file_ids")));
            format!(
                "route=chain-task status={} phase={phase} file_id={file_id} params_file_ids={params_file_ids}",
                response.status
            )
        }
        RouteKind::DecompressSubmit => {
            let status_label = match body.get("status").and_then(Value::as_str) {
                Some("OK") => "OK",
                Some("PASS_WORD_EMPTY") => "PASS_WORD_EMPTY",
                Some("PASS_WORD_ERROR") => "PASS_WORD_ERROR",
                Some(_) => "other-string",
                None => field_kind(body.get("status")),
            };
            format!(
                "route=decompress status={} receipt_status={status_label} task_id={} file_id={file_id} phase={phase}",
                response.status,
                field_kind(body.get("task_id"))
            )
        }
        RouteKind::FileDetail => {
            let params = body.get("params");
            format!(
                "status={} params={} global_file_root={}",
                response.status,
                field_kind(params),
                field_kind(params.and_then(|params| params.get("global_file_root")))
            )
        }
        RouteKind::ChainChildren => format!(
            "{} files={}",
            status_and_error(response),
            array_count(body.get("files"))
        ),
        RouteKind::BatchCopy => format!(
            "{} task_id={}",
            status_and_error(response),
            field_kind(body.get("task_id"))
        ),
        RouteKind::TaskList => format!(
            "{} tasks={}",
            status_and_error(response),
            array_count(body.get("tasks"))
        ),
    };
    verdict(kind.stage(), &label);
}

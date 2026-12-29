//! `/decompress/v1/*` (ARC-01..03) for archives without a virtual root.
//!
//! ARC-01 is a read-only POST and uses the retrying read path; ARC-02 is a
//! write sent exactly once. The `files` of ARC-02 are the unmodified ARC-01
//! rows of the selected members: they live only for the duration of one
//! submission and are never logged.

use mypikpak_core::cloud::ports::ExtractStatus;
use mypikpak_core::retry::run_retry;
use mypikpak_domain::{cloud::ArchiveExtractState, error::DomainError, http::HttpClass};
use serde_json::{Value, json};

use crate::ops::archive::route::DecompressMeta;
use crate::ops::archive::scan::{WALK_DEPTH_CAP, is_safe_member_name};
use crate::ops::client::{Client, add_query, definite_error_code, request};
use crate::transport::sleeper::CoreRetrySleeper;
use crate::transport::tuning::ARCHIVE_LIST_TIMEOUT_RETRY_POLICY;
use crate::transport::{ApiTransport, Sleeper, classify};
use crate::wire::flex::number_opt;
use crate::wire::{TaskPhase, decode_task};

const STATUS_OK: &str = "OK";
const STATUS_PASSWORD_EMPTY: &str = "PASS_WORD_EMPTY";
const STATUS_PASSWORD_ERROR: &str = "PASS_WORD_ERROR";
const STATUS_INVALID_FORMAT: &str = "INVALID_FILE_FORMAT";
const STATUS_FILE_LIST_TIMEOUT: &str = "FILE_LIST_TIMEOUT";

/// One verified ARC-01 row. Deliberately not `Debug` (`raw` is account data).
pub(crate) struct MemberRow {
    pub(crate) path: String,
    pub(crate) is_directory: bool,
    pub(crate) size_bytes: u64,
    raw: Value,
}

/// The request one ARC-01/ARC-02 call works on.
pub(crate) struct DecompressTarget<'a> {
    pub(crate) archive_id: &'a str,
    pub(crate) meta: &'a DecompressMeta,
    pub(crate) password: &'a str,
    pub(crate) diag: &'a (dyn Fn(String) + Send + Sync),
}

fn status_error(status: Option<&str>) -> Option<DomainError> {
    match status {
        Some(STATUS_PASSWORD_EMPTY) => Some(DomainError::ArchivePasswordRequired),
        Some(STATUS_PASSWORD_ERROR) => Some(DomainError::ArchivePasswordIncorrect),
        Some(STATUS_INVALID_FORMAT) => Some(DomainError::ArchiveCorrupted),
        Some(STATUS_FILE_LIST_TIMEOUT) => Some(DomainError::ArchiveNotReady),
        _ => None,
    }
}

/// Whether the wire `current_path` names the requested relative folder. The
/// root is `""` or `"/"`; a nested folder may carry one leading and one
/// trailing slash. Nothing between those boundary slashes is normalized.
fn is_current_folder(current: &str, requested: &str) -> bool {
    if requested.is_empty() {
        return matches!(current, "" | "/");
    }
    let relative = current.strip_prefix('/').unwrap_or(current);
    relative.strip_suffix('/').unwrap_or(relative) == requested
}

/// ARC-01: one folder of the package. The endpoint has no proven paging, so
/// the answer is the whole folder. The verdict is read from `status` only:
/// failure answers keep the other keys with empty values.
///
/// LC-131 R1: `FILE_LIST_TIMEOUT` means a freshly uploaded archive is still
/// being prepared. Retry read-only listing up to two times, 1 s apart, via
/// the shared retry entry point before surfacing `ArchiveNotReady`.
pub(crate) async fn list_folder<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    target: &DecompressTarget<'_>,
    inner_path: &str,
) -> Result<Vec<MemberRow>, DomainError> {
    struct ListState<'a, T: ApiTransport, S: Sleeper> {
        client: &'a Client<T, S>,
        target: &'a DecompressTarget<'a>,
        inner_path: &'a str,
    }
    let mut state = ListState {
        client,
        target,
        inner_path,
    };
    let sleeper = CoreRetrySleeper::new(client.sleeper());
    run_retry(
        &ARCHIVE_LIST_TIMEOUT_RETRY_POLICY,
        false,
        &sleeper,
        &mut state,
        |state: &mut ListState<'_, T, S>| {
            let client = state.client;
            let target = state.target;
            let inner_path = state.inner_path;
            Box::pin(async move { list_folder_once(client, target, inner_path).await })
        },
        |error| match error {
            DomainError::ArchiveNotReady => HttpClass::Retryable {
                retry_after_ms: None,
            },
            _ => HttpClass::InvalidInput,
        },
    )
    .await
}

async fn list_folder_once<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    target: &DecompressTarget<'_>,
    inner_path: &str,
) -> Result<Vec<MemberRow>, DomainError> {
    let trimmed_inner = inner_path.trim_end_matches('/');
    // LC-28 (b): ARC-01 sends nested folder paths with the trailing slash.
    let request_path = if trimmed_inner.is_empty() {
        String::new()
    } else {
        format!("{trimmed_inner}/")
    };
    let body = json!({
        "gcid": target.meta.gcid,
        "path": request_path,
        "file_id": target.archive_id,
        "password": target.password,
    });
    let response = client
        .read_detailed(
            request("POST", "/decompress/v1/list", vec![], Some(body)),
            None,
        )
        .await
        .map_err(|(error, _)| error)?;
    let status = response.body.get("status").and_then(Value::as_str);
    if let Some(error) = status_error(status) {
        return Err(error);
    }
    let current = response.body.get("current_path").and_then(Value::as_str);
    if status != Some(STATUS_OK)
        || !current.is_some_and(|current| is_current_folder(current, trimmed_inner))
    {
        return Err(DomainError::DriveInvalidResponse);
    }
    let rows = response
        .body
        .get("files")
        .and_then(Value::as_array)
        .ok_or(DomainError::DriveInvalidResponse)?;
    let prefix = if trimmed_inner.is_empty() {
        String::new()
    } else {
        format!("{trimmed_inner}/")
    };
    let mut members = Vec::with_capacity(rows.len());
    for row in rows {
        let name = row
            .get("filename")
            .and_then(Value::as_str)
            .ok_or(DomainError::DriveInvalidResponse)?;
        // PV4-02: one unsafe member never costs the whole directory.
        if !is_safe_member_name(name) {
            continue;
        }
        let path = format!("{prefix}{name}");
        let is_directory = row.get("kind").and_then(Value::as_str) == Some("drive#folder");
        let wire_path = row.get("path").and_then(Value::as_str);
        // LC-28 (a)/(d): allow at most one leading and one trailing slash; skip
        // and log shape-only diagnostics for any row that still mismatches.
        if !wire_path.is_some_and(|wire| is_current_folder(wire, &path)) {
            let (leading, trailing) = wire_path.map_or((0, 0), |wire| {
                (
                    wire.bytes().take_while(|&b| b == b'/').count(),
                    wire.bytes().rev().take_while(|&b| b == b'/').count(),
                )
            });
            (target.diag)(format!(
                "op=archive.list code=row_skipped dir={is_directory} leading={leading} trailing={trailing}"
            ));
            continue;
        }
        members.push(MemberRow {
            path,
            is_directory,
            size_bytes: row.get("filesize").and_then(number_opt).unwrap_or(0),
            raw: row.clone(),
        });
    }
    if !rows.is_empty() && members.is_empty() {
        return Err(DomainError::DriveInvalidResponse);
    }
    Ok(members)
}

/// `parent` of a selected member path; unsafe or over-deep paths are invalid.
fn parent_of(path: &str) -> Result<&str, DomainError> {
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() > WALK_DEPTH_CAP || !segments.iter().copied().all(is_safe_member_name) {
        return Err(DomainError::InvalidInput);
    }
    Ok(path.rsplit_once('/').map_or("", |(parent, _)| parent))
}

/// Every selected path must match exactly one row of its parent's listing.
/// Each parent is listed once; rows come back in selection order.
async fn selected_rows<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    target: &DecompressTarget<'_>,
    selected_paths: &[String],
) -> Result<Vec<Value>, DomainError> {
    let mut parents: Vec<&str> = Vec::new();
    for path in selected_paths {
        let parent = parent_of(path)?;
        if !parents.contains(&parent) {
            parents.push(parent);
        }
    }
    let mut chosen: Vec<Option<Value>> = vec![None; selected_paths.len()];
    for parent in parents {
        let rows = list_folder(client, target, parent).await?;
        for (path, slot) in selected_paths.iter().zip(chosen.iter_mut()) {
            if parent_of(path)? != parent {
                continue;
            }
            let mut matches = rows.iter().filter(|row| row.path == *path);
            match (matches.next(), matches.next()) {
                (Some(row), None) => *slot = Some(row.raw.clone()),
                _ => return Err(DomainError::InvalidInput),
            }
        }
    }
    chosen
        .into_iter()
        .map(|row| row.ok_or(DomainError::InvalidInput))
        .collect()
}

/// ARC-02. An empty selection means "all" (`files: []`); the root is still
/// listed first so a password answer arrives before any write.
pub(crate) async fn submit<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    target: &DecompressTarget<'_>,
    selected_paths: &[String],
) -> Result<String, DomainError> {
    let files = if selected_paths.is_empty() {
        list_folder(client, target, "").await?;
        Vec::new()
    } else {
        selected_rows(client, target, selected_paths).await?
    };
    let body = json!({
        "gcid": target.meta.gcid,
        "password": target.password,
        "file_id": target.archive_id,
        "files": files,
        "default_parent": true,
    });
    let response = client
        .send_write(request(
            "POST",
            "/decompress/v1/decompress",
            vec![],
            Some(body),
        ))
        .await
        .map_err(ambiguous_as_unknown)?;
    let status = response.body.get("status").and_then(Value::as_str);
    // SPC-F2: the decompress status field is a structured refusal slot too.
    if let Some(error) = status.and_then(classify::quota_refusal) {
        return Err(error);
    }
    if let Some(error) = status_error(status) {
        return Err(error);
    }
    response
        .body
        .get("task_id")
        .and_then(Value::as_str)
        .filter(|id| status == Some(STATUS_OK) && !id.is_empty())
        .map(str::to_owned)
        .ok_or(DomainError::OutcomeUnknown)
}

/// Core settles an extraction as unresolved only on `OutcomeUnknown`; any
/// other error leaves the row pending and therefore replayable.
pub(crate) fn ambiguous_as_unknown(error: DomainError) -> DomainError {
    match error {
        DomainError::MutationUnknown => DomainError::OutcomeUnknown,
        other => other,
    }
}

/// ARC-03. The answer carries a percentage but no member counts, so the
/// counts stay 0/0.
pub(crate) async fn progress<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    task_id: &str,
) -> Result<ExtractStatus, DomainError> {
    let mut query = Vec::new();
    add_query(&mut query, "task_id", task_id);
    let response = match client
        .read(request("GET", "/decompress/v1/progress", query, None))
        .await
    {
        Ok(response) => response,
        Err(DomainError::DriveNotFound) => return Err(DomainError::TaskNotFound),
        Err(error) => return Err(error),
    };
    let wire = decode_task(&response.body).map_err(|_| DomainError::DriveInvalidResponse)?;
    let state = match wire.phase {
        Some(TaskPhase::Complete) => ArchiveExtractState::Completed,
        Some(TaskPhase::Pending) | Some(TaskPhase::Running) | Some(TaskPhase::Paused) => {
            ArchiveExtractState::Extracting
        }
        Some(TaskPhase::Error) => ArchiveExtractState::Failed,
        Some(TaskPhase::Unknow) | Some(TaskPhase::Unknown) | None => {
            ArchiveExtractState::OutcomeUnknown
        }
    };
    // SPC-B02: a quota refusal in the task's own code field is a definite end.
    let refusal = (state == ArchiveExtractState::Failed)
        .then(|| crate::ops::task_wait::task_failure(&wire))
        .flatten();
    let progress = wire
        .progress_percent()
        .filter(|value| value.is_finite())
        .map(|value| value.round().clamp(0.0, 100.0) as u8);
    let result_folder_id = (state == ArchiveExtractState::Completed)
        .then(|| wire.file_id.filter(|id| !id.trim().is_empty()))
        .flatten();
    Ok(ExtractStatus {
        state,
        completed_count: 0,
        total_count: 0,
        result_folder_id,
        error_code: refusal.map(|error| definite_error_code(error).to_owned()),
        progress,
    })
}

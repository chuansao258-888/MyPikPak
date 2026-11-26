// Upload-only live_check mode (gated by MYPIKPAK_LIVE=1 + MYPIKPAK_LIVE_UPLOAD=1).
// Exercises PikPakUpload + production OSS transport + desktop GCID against a
// dedicated remote folder and performs recoverable trash cleanup on exit.

use std::{
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use mypikpak_core::{
    drive::DriveRemote,
    transfers::ports::{
        UploadPart, UploadPlan, UploadRemote, UploadResult, UploadTarget, UploadWrite,
    },
    trash::TrashRemote,
};
use mypikpak_desktop::platform::gcid_bytes;
use mypikpak_domain::{
    drive::{EntryId, FolderCreateOutcome, MutationOutcome},
    error::DomainError,
    session::AccountScope,
    transfers::{OperationId, UploadReceipt},
};
use mypikpak_provider_pikpak::{
    ApiHost, ApiRequest, ApiResponse, ApiTransport, HandleSource, ObjectStorage, OssHttpPort,
    OssObjectStorage, PikPakDrive, PikPakUpload, ReqwestOssHttpPort, WHOLE_UPLOAD_MAX_BYTES,
    transport::TransportFuture,
    wire::{ProbeWire, resumable},
};
use serde_json::Value;

pub(crate) const CONTROL_TIMEOUT: Duration = Duration::from_secs(45);
const WHOLE_TIMEOUT: Duration = Duration::from_secs(180);
const PART_TIMEOUT: Duration = Duration::from_secs(120);
const FINAL_PART_TIMEOUT: Duration = Duration::from_secs(180);
pub(crate) const CLEANUP_TIMEOUT: Duration = Duration::from_secs(90);

const SMALL_PAYLOAD_BYTES: usize = 4096;
const MULTIPART_TAIL_BYTES: usize = 64 * 1024;

pub(crate) type LiveUpload<T> = PikPakUpload<ProbeDiagTransport<T>, dyn ObjectStorage>;

/// Upload-only diagnostics for `POST /drive/v1/files`. Output is built solely
/// from the numeric status and fixed labels, never from response text.
pub(crate) struct ProbeDiagTransport<T>(pub(crate) Arc<T>);

impl<T: ApiTransport> ApiTransport for ProbeDiagTransport<T> {
    fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a> {
        let is_probe = request.method == "POST"
            && request.host == ApiHost::Drive
            && request.path == "/drive/v1/files"
            && request.segments.is_empty();
        let response = self.0.send(request);
        if !is_probe {
            return response;
        }
        Box::pin(async move {
            let result = response.await;
            match &result {
                Ok(response) => print_probe_diagnostics(response),
                Err(_) => super::verdict("diag.upload.probe.http", "no-response"),
            }
            result
        })
    }
}

pub(crate) fn field_kind(value: Option<&Value>) -> &'static str {
    match value {
        None => "missing",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "bool",
        Some(Value::Number(_)) => "number",
        Some(Value::String(text)) if text.is_empty() => "empty-string",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

pub(crate) fn phase_label(value: Option<&Value>) -> &'static str {
    match value.and_then(Value::as_str) {
        Some("PHASE_TYPE_UNKNOW") => "PHASE_TYPE_UNKNOW",
        Some("PHASE_TYPE_PENDING") => "PHASE_TYPE_PENDING",
        Some("PHASE_TYPE_RUNNING") => "PHASE_TYPE_RUNNING",
        Some("PHASE_TYPE_PAUSED") => "PHASE_TYPE_PAUSED",
        Some("PHASE_TYPE_ERROR") => "PHASE_TYPE_ERROR",
        Some("PHASE_TYPE_COMPLETE") => "PHASE_TYPE_COMPLETE",
        Some(_) => "other-string",
        None => field_kind(value),
    }
}

fn error_label(value: Option<&Value>) -> &'static str {
    match value.and_then(Value::as_str) {
        Some("unauthenticated") => "unauthenticated",
        Some("captcha_required") => "captcha_required",
        Some("captcha_invalid") => "captcha_invalid",
        Some("invalid_argument") => "invalid_argument",
        Some("file_not_found") => "file_not_found",
        Some("file_space_not_enough") => "file_space_not_enough",
        Some(_) => "other-string",
        None => field_kind(value),
    }
}

fn print_probe_diagnostics(response: &ApiResponse) {
    let body = &response.body;
    super::verdict(
        "diag.upload.probe.http",
        &format!(
            "status={} body={} error={}",
            response.status,
            field_kind(Some(body)),
            error_label(body.get("error"))
        ),
    );

    let file = body.get("file");
    super::verdict(
        "diag.upload.probe.file",
        &format!(
            "file={} phase={} id={} name={}",
            field_kind(file),
            phase_label(file.and_then(|file| file.get("phase"))),
            field_kind(file.and_then(|file| file.get("id"))),
            field_kind(file.and_then(|file| file.get("name")))
        ),
    );

    let resumable_wire = body.get("resumable");
    let params = resumable_wire.and_then(|wire| wire.get("params"));
    super::verdict(
        "diag.upload.probe.resumable",
        &format!(
            "resumable={} params={}",
            field_kind(resumable_wire),
            field_kind(params)
        ),
    );
    // (field, expected kind): the keys are code-authored; only kinds are read.
    for (key, expected) in [
        ("bucket", "string"),
        ("endpoint", "string"),
        ("cname", "bool-or-string"),
        ("key", "string"),
        ("access_key_id", "string"),
        ("access_key_secret", "string"),
        ("security_token", "string"),
        ("expiration", "optional-string"),
    ] {
        super::verdict(
            "diag.upload.probe.param",
            &format!(
                "field={key} expected={expected} actual={}",
                field_kind(params.and_then(|params| params.get(key)))
            ),
        );
    }

    let task = body.get("task");
    super::verdict(
        "diag.upload.probe.task",
        &format!(
            "task={} id={}",
            field_kind(task),
            field_kind(task.and_then(|task| task.get("id")))
        ),
    );

    // The parser's classification of the body, independent of HTTP status.
    let parsed = match resumable::parse_probe(body) {
        Ok(ProbeWire::Instant { .. }) => "instant",
        Ok(ProbeWire::Resumable { .. }) => "resumable",
        Err(_) => "invalid",
    };
    super::verdict("diag.upload.probe.parse", parsed);
}

pub(crate) fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

fn synthetic_payload(len: usize) -> Result<Vec<u8>, getrandom::Error> {
    let mut bytes = vec![0_u8; len];
    getrandom::getrandom(&mut bytes)?;
    Ok(bytes)
}

pub(crate) async fn run_bounded<T, F>(
    timeout: Duration,
    fut: F,
) -> Result<Result<T, DomainError>, ()>
where
    F: Future<Output = Result<T, DomainError>>,
{
    tokio::time::timeout(timeout, fut).await.map_err(|_| ())
}

fn validate_receipt(receipt: &UploadReceipt, expected_name: &str) -> bool {
    !receipt.remote_entry_id.0.is_empty() && receipt.final_name == expected_name
}

async fn check_result<T: ApiTransport>(
    upload: &LiveUpload<T>,
    scope: &AccountScope,
    operation: &OperationId,
    expected: &UploadReceipt,
    stage: &str,
) -> bool {
    match run_bounded(CONTROL_TIMEOUT, upload.get_upload_result(scope, operation)).await {
        Ok(Ok(UploadResult::Confirmed(receipt))) if receipt == *expected => {
            super::verdict(stage, "PASS");
            true
        }
        Ok(Ok(UploadResult::Confirmed(_))) => {
            super::verdict(stage, "FAIL (receipt-mismatch)");
            false
        }
        Ok(Ok(other)) => {
            super::verdict(stage, &format!("FAIL ({other:?})"));
            false
        }
        Ok(Err(error)) => {
            super::verdict(stage, &format!("FAIL ({error:?})"));
            false
        }
        Err(()) => {
            super::verdict(stage, "FAIL (timeout)");
            false
        }
    }
}

fn build_target(folder_id: &EntryId, name: String) -> UploadTarget {
    UploadTarget {
        folder: Some(folder_id.clone()),
        folder_group: folder_id.0.clone(),
        relative_dir: String::new(),
        name,
    }
}

pub(crate) async fn run_whole<T: ApiTransport>(
    upload: &LiveUpload<T>,
    scope: &AccountScope,
    folder_id: &EntryId,
    bytes: &[u8],
    name: String,
    operation: OperationId,
) -> Option<UploadReceipt> {
    let hash = gcid_bytes(bytes);
    let target = build_target(folder_id, name);
    let write = UploadWrite {
        operation: &operation,
        target: &target,
        size: bytes.len() as u64,
        hash: &hash,
    };
    match run_bounded(CONTROL_TIMEOUT, upload.probe_instant(scope, &write)).await {
        Ok(Ok(UploadPlan::Whole)) => super::verdict("upload.whole.probe", "PASS plan=Whole"),
        Ok(Ok(_)) => {
            super::verdict("upload.whole.probe", "FAIL (unexpected-plan)");
            return None;
        }
        Ok(Err(error)) => {
            super::verdict("upload.whole.probe", &format!("FAIL ({error:?})"));
            return None;
        }
        Err(()) => {
            super::verdict("upload.whole.probe", "FAIL (timeout)");
            return None;
        }
    }
    let receipt = match run_bounded(
        WHOLE_TIMEOUT,
        upload.upload_whole(scope, &write, bytes.to_vec()),
    )
    .await
    {
        Ok(Ok(receipt)) => {
            if !validate_receipt(&receipt, &target.name) {
                super::verdict("upload.whole.put", "FAIL (invalid-receipt)");
                return None;
            }
            super::verdict("upload.whole.put", &format!("PASS bytes={}", bytes.len()));
            receipt
        }
        Ok(Err(error)) => {
            super::verdict("upload.whole.put", &format!("FAIL ({error:?})"));
            return None;
        }
        Err(()) => {
            super::verdict("upload.whole.put", "FAIL (timeout)");
            return None;
        }
    };
    check_result(upload, scope, &operation, &receipt, "upload.whole.result")
        .await
        .then_some(receipt)
}

async fn run_multipart<T: ApiTransport>(
    upload: &LiveUpload<T>,
    scope: &AccountScope,
    folder_id: &EntryId,
    bytes: &[u8],
    name: String,
    operation: OperationId,
) -> bool {
    let hash = gcid_bytes(bytes);
    let target = build_target(folder_id, name);
    let write = UploadWrite {
        operation: &operation,
        target: &target,
        size: bytes.len() as u64,
        hash: &hash,
    };
    let part_bytes = match run_bounded(CONTROL_TIMEOUT, upload.probe_instant(scope, &write)).await {
        Ok(Ok(UploadPlan::Parts { part_bytes })) if part_bytes > 0 && bytes.len() > part_bytes => {
            super::verdict(
                "upload.parts.probe",
                &format!("PASS plan=Parts part_bytes={part_bytes}"),
            );
            part_bytes
        }
        Ok(Ok(_)) => {
            super::verdict("upload.parts.probe", "FAIL (unexpected-plan)");
            return false;
        }
        Ok(Err(error)) => {
            super::verdict("upload.parts.probe", &format!("FAIL ({error:?})"));
            return false;
        }
        Err(()) => {
            super::verdict("upload.parts.probe", "FAIL (timeout)");
            return false;
        }
    };

    let total_len = bytes.len() as u64;
    let mut offset = 0_u64;
    let mut session: Option<String> = None;
    let mut parts_sent = 0_u32;
    let mut final_receipt: Option<UploadReceipt> = None;

    for chunk in bytes.chunks(part_bytes) {
        let chunk_len = chunk.len() as u64;
        let expected_next = offset + chunk_len;
        let last = expected_next == total_len;
        let timeout = if last {
            FINAL_PART_TIMEOUT
        } else {
            PART_TIMEOUT
        };
        let part = UploadPart {
            offset,
            bytes: chunk.to_vec(),
            session: session.as_deref(),
            last,
        };
        match run_bounded(timeout, upload.upload_part(scope, &write, part)).await {
            Ok(Ok((handle, next_offset, maybe_receipt))) => {
                if handle.is_empty() || next_offset != expected_next {
                    super::verdict("upload.parts.send", "FAIL (invalid-offset-or-handle)");
                    return false;
                }
                if last {
                    let Some(receipt) = maybe_receipt else {
                        super::verdict("upload.parts.send", "FAIL (missing-final-receipt)");
                        return false;
                    };
                    if !validate_receipt(&receipt, &target.name) {
                        super::verdict("upload.parts.send", "FAIL (invalid-final-receipt)");
                        return false;
                    }
                    final_receipt = Some(receipt);
                } else if maybe_receipt.is_some() {
                    super::verdict("upload.parts.send", "FAIL (premature-receipt)");
                    return false;
                }
                session = Some(handle);
                offset = next_offset;
                parts_sent += 1;
            }
            Ok(Err(error)) => {
                super::verdict("upload.parts.send", &format!("FAIL ({error:?})"));
                return false;
            }
            Err(()) => {
                super::verdict("upload.parts.send", "FAIL (timeout)");
                return false;
            }
        }
    }

    if parts_sent < 2 {
        super::verdict("upload.parts.send", "FAIL (too-few-parts)");
        return false;
    }
    let Some(receipt) = final_receipt else {
        super::verdict("upload.parts.send", "FAIL (missing-final-receipt)");
        return false;
    };
    super::verdict(
        "upload.parts.send",
        &format!("PASS parts={parts_sent} bytes={total_len}"),
    );
    check_result(upload, scope, &operation, &receipt, "upload.parts.result").await
}

async fn run_instant_hit<T: ApiTransport>(
    upload: &LiveUpload<T>,
    scope: &AccountScope,
    folder_id: &EntryId,
    bytes: &[u8],
    name: String,
    operation: OperationId,
    original_id: &EntryId,
) -> bool {
    let hash = gcid_bytes(bytes);
    let target = build_target(folder_id, name);
    let write = UploadWrite {
        operation: &operation,
        target: &target,
        size: bytes.len() as u64,
        hash: &hash,
    };
    match run_bounded(CONTROL_TIMEOUT, upload.probe_instant(scope, &write)).await {
        Ok(Ok(UploadPlan::InstantHit)) => {
            super::verdict("upload.instant.probe", "PASS plan=InstantHit");
        }
        Ok(Ok(_)) => {
            super::verdict("upload.instant.probe", "FAIL (expected-InstantHit)");
            return false;
        }
        Ok(Err(error)) => {
            super::verdict("upload.instant.probe", &format!("FAIL ({error:?})"));
            return false;
        }
        Err(()) => {
            super::verdict("upload.instant.probe", "FAIL (timeout)");
            return false;
        }
    }
    let receipt = match run_bounded(CONTROL_TIMEOUT, upload.commit_instant(scope, &write)).await {
        Ok(Ok(receipt)) => {
            if !validate_receipt(&receipt, &target.name) {
                super::verdict("upload.instant.commit", "FAIL (invalid-receipt)");
                return false;
            }
            if &receipt.remote_entry_id == original_id {
                super::verdict("upload.instant.commit", "FAIL (same-entry)");
                return false;
            }
            super::verdict("upload.instant.commit", "PASS");
            receipt
        }
        Ok(Err(error)) => {
            super::verdict("upload.instant.commit", &format!("FAIL ({error:?})"));
            return false;
        }
        Err(()) => {
            super::verdict("upload.instant.commit", "FAIL (timeout)");
            return false;
        }
    };
    check_result(upload, scope, &operation, &receipt, "upload.instant.result").await
}

pub(crate) fn build_live_upload<T: ApiTransport + 'static>(
    transport: Arc<T>,
    handle_prefix: &'static str,
) -> Option<LiveUpload<T>> {
    let oss_http: Arc<dyn OssHttpPort> = match ReqwestOssHttpPort::new() {
        Ok(port) => Arc::new(port),
        Err(_) => {
            super::verdict("upload.oss-init", "FAIL (http-init)");
            return None;
        }
    };
    let objects: Arc<dyn ObjectStorage> = Arc::new(OssObjectStorage::new(oss_http));
    let counter = Arc::new(AtomicU64::new(0));
    let handle_source: HandleSource = {
        let counter = Arc::clone(&counter);
        Arc::new(move || {
            Some(format!(
                "{handle_prefix}{}",
                counter.fetch_add(1, Ordering::SeqCst)
            ))
        })
    };
    Some(PikPakUpload::new(
        ProbeDiagTransport(transport),
        objects,
        handle_source,
    ))
}

pub(crate) async fn trash_folder<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    folder_id: &EntryId,
    stage: &str,
) -> bool {
    match run_bounded(
        CLEANUP_TIMEOUT,
        drive.move_to_trash(scope, std::slice::from_ref(folder_id)),
    )
    .await
    {
        Ok(Ok(results)) => {
            let ok = results.len() == 1 && results[0].outcome == MutationOutcome::Succeeded;
            if ok {
                super::verdict(stage, "PASS");
            } else {
                super::verdict(stage, "FAIL (mutation-not-succeeded)");
            }
            ok
        }
        Ok(Err(error)) => {
            super::verdict(stage, &format!("FAIL ({error:?})"));
            false
        }
        Err(()) => {
            super::verdict(stage, "FAIL (timeout)");
            false
        }
    }
}

pub(crate) async fn run_upload_check<T: ApiTransport + 'static>(
    scope: &AccountScope,
    drive: &PikPakDrive<Arc<T>>,
    transport: Arc<T>,
) -> bool {
    let Some(upload) = build_live_upload(transport, "live-upload-h") else {
        return false;
    };

    let (Ok(small_bytes), Ok(multipart_bytes)) = (
        synthetic_payload(SMALL_PAYLOAD_BYTES),
        synthetic_payload(WHOLE_UPLOAD_MAX_BYTES as usize + MULTIPART_TAIL_BYTES),
    ) else {
        super::verdict("upload.fixtures", "FAIL (random-source)");
        return false;
    };
    let stamp = unix_secs();
    let nonce = u64::from_le_bytes(small_bytes[..8].try_into().expect("fixed-size fixture"));
    let folder_name = format!("P02-upload-{stamp}-{nonce:08x}");

    let folder_id = match run_bounded(
        CONTROL_TIMEOUT,
        drive.create_folder(scope, None, &folder_name),
    )
    .await
    {
        Ok(Ok(FolderCreateOutcome::Created(entry))) => {
            super::verdict("upload.folder.create", "PASS");
            entry.id
        }
        Ok(Ok(FolderCreateOutcome::NameConflict { .. })) => {
            super::verdict("upload.folder.create", "FAIL (unexpected-conflict)");
            return false;
        }
        Ok(Err(error)) => {
            super::verdict("upload.folder.create", &format!("FAIL ({error:?})"));
            if error == DomainError::MutationUnknown {
                super::verdict(
                    "upload.cleanup.note",
                    &format!("inspect test folder {folder_name}"),
                );
            }
            return false;
        }
        Err(()) => {
            super::verdict("upload.folder.create", "FAIL (timeout)");
            super::verdict(
                "upload.cleanup.note",
                &format!("inspect test folder {folder_name}"),
            );
            return false;
        }
    };

    let whole_receipt = run_whole(
        &upload,
        scope,
        &folder_id,
        &small_bytes,
        format!("whole-{stamp}-{nonce:08x}.bin"),
        OperationId(format!("live-upload-whole-{stamp}-{nonce:08x}")),
    )
    .await;

    let multipart_ok = run_multipart(
        &upload,
        scope,
        &folder_id,
        &multipart_bytes,
        format!("multipart-{stamp}-{nonce:08x}.bin"),
        OperationId(format!("live-upload-parts-{stamp}-{nonce:08x}")),
    )
    .await;

    let instant_ok = if let Some(original) = &whole_receipt {
        run_instant_hit(
            &upload,
            scope,
            &folder_id,
            &small_bytes,
            format!("instant-{stamp}-{nonce:08x}.bin"),
            OperationId(format!("live-upload-instant-{stamp}-{nonce:08x}")),
            &original.remote_entry_id,
        )
        .await
    } else {
        super::verdict("upload.instant.probe", "BLOCKED (whole-failed)");
        false
    };

    let cleanup_ok = trash_folder(drive, scope, &folder_id, "upload.cleanup.trash").await;

    if !cleanup_ok {
        super::verdict(
            "upload.cleanup.note",
            &format!("inspect test folder {folder_name}"),
        );
    }
    whole_receipt.is_some() && multipart_ok && instant_ok && cleanup_ok
}

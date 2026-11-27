// Copy-only live_check mode (gated by MYPIKPAK_LIVE=1 + MYPIKPAK_LIVE_COPY=1).
// Proves how a `POST /drive/v1/files:batchCopy` task_id is polled (API-I35):
// singular `GET /drive/v1/tasks/<id>` vs plural `GET /drive/v1/tasks` with
// `id.in` and `phase.in` filters.
// Sequence: create root `p03_copy_probe_<nonce>` -> create `target` subfolder ->
// upload 64-byte text fixture into root -> raw `POST /drive/v1/files:batchCopy` ->
// poll all 3 variants every 2 s for up to 60 s -> list `target` children ->
// recoverable trash cleanup of root folder only (no permanent delete).
// Prints ONLY sanitized verdicts — never tokens, ids, names, URLs or bodies.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mypikpak_core::drive::DriveRemote;
use mypikpak_domain::{
    drive::{
        DriveEntry, DriveListQuery, EntryId, EntryKind, FilterCategory, FolderCreateOutcome,
        SortDirection, SortField,
    },
    session::AccountScope,
    transfers::OperationId,
};
use mypikpak_provider_pikpak::{ApiHost, ApiRequest, ApiResponse, ApiTransport, PikPakDrive};
use serde_json::{Value, json};

use super::upload::{
    CONTROL_TIMEOUT, build_live_upload, phase_label, run_bounded, run_whole, trash_folder,
};

const TARGET_FOLDER_NAME: &str = "target";
const FIXTURE_FILE_NAME: &str = "copy-fixture.txt";
const FIXTURE_LEN: usize = 64;
const POLL_INTERVAL: Duration = Duration::from_secs(2);
const POLL_BUDGET: Duration = Duration::from_secs(60);

pub(crate) fn random_nonce() -> Option<u128> {
    let mut bytes = [0_u8; 16];
    getrandom::getrandom(&mut bytes).ok()?;
    Some(u128::from_le_bytes(bytes))
}

pub(crate) fn fixture_payload(nonce: u128) -> Vec<u8> {
    let mut payload = format!("{nonce:032x}").into_bytes();
    payload.extend(
        (0_u32..(FIXTURE_LEN - payload.len()) as u32).map(|index| b'A' + (index % 26) as u8),
    );
    payload
}

pub(crate) fn status_class(status: u16) -> &'static str {
    match status {
        200..=299 => "2xx",
        300..=399 => "3xx",
        400..=499 => "4xx",
        500..=599 => "5xx",
        _ => "other",
    }
}

fn is_present(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(_) => true,
    }
}

fn is_terminal_phase(phase: &str) -> bool {
    matches!(phase, "PHASE_TYPE_COMPLETE" | "PHASE_TYPE_ERROR")
}

/// Only a `Created` answer is accepted; conflicts, errors and timeouts are
/// never resolved by looking the name up.
pub(crate) async fn create_fixture<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    parent: Option<&EntryId>,
    name: &str,
    stage: &str,
) -> Option<DriveEntry> {
    let failure = match run_bounded(CONTROL_TIMEOUT, drive.create_folder(scope, parent, name)).await
    {
        Ok(Ok(FolderCreateOutcome::Created(entry))) => {
            if !entry.id.0.trim().is_empty()
                && entry.kind == EntryKind::Folder
                && entry.name == name
            {
                super::verdict(stage, "PASS");
                return Some(entry);
            }
            "FAIL (invalid-created-entry)".to_owned()
        }
        Ok(Ok(FolderCreateOutcome::NameConflict { .. })) => "FAIL (unexpected-conflict)".to_owned(),
        Ok(Err(error)) => format!("FAIL ({error:?})"),
        Err(()) => "FAIL (timeout)".to_owned(),
    };
    super::verdict(stage, &failure);
    None
}

async fn send_bounded<T: ApiTransport>(
    transport: &Arc<T>,
    request: ApiRequest,
) -> Result<ApiResponse, &'static str> {
    match tokio::time::timeout(CONTROL_TIMEOUT, transport.send(request)).await {
        Ok(Ok(response)) => Ok(response),
        Ok(Err(_)) => Err("transport-error"),
        Err(_) => Err("timeout"),
    }
}

async fn submit_batch_copy<T: ApiTransport>(
    transport: &Arc<T>,
    fixture_id: &EntryId,
    target_id: &EntryId,
) -> Option<String> {
    let request = ApiRequest {
        method: "POST".into(),
        host: ApiHost::Drive,
        path: "/drive/v1/files:batchCopy".into(),
        segments: vec![],
        query: vec![("unzip_password".to_owned(), String::new())],
        headers: vec![],
        body: Some(json!({
            "ids": [fixture_id.0.clone()],
            "to": { "parent_id": target_id.0.clone() },
            "with": [],
        })),
    };
    match send_bounded(transport, request).await {
        Ok(response) => {
            let class = status_class(response.status);
            let task_id = response
                .body
                .get("task_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned);
            let present = task_id.is_some();
            let ok = (200..300).contains(&response.status) && present;
            super::verdict(
                "copy.batch_copy",
                &format!(
                    "{} status_class={class} task_id_present={present}",
                    if ok { "PASS" } else { "FAIL" }
                ),
            );
            if ok { task_id } else { None }
        }
        Err(reason) => {
            super::verdict("copy.batch_copy", &format!("FAIL ({reason})"));
            None
        }
    }
}

fn task_field_summary(task: Option<&Value>) -> (&'static str, bool, bool, bool) {
    let Some(task) = task else {
        return ("missing", false, false, false);
    };
    let phase = phase_label(task.get("phase"));
    let params_file_ids = is_present(task.get("params").and_then(|p| p.get("file_ids")));
    let file_id = is_present(task.get("file_id"));
    let file_name = is_present(task.get("file_name"));
    (phase, params_file_ids, file_id, file_name)
}

async fn poll_singular<T: ApiTransport>(
    transport: &Arc<T>,
    task_id: &str,
    attempt: u32,
) -> Option<&'static str> {
    let request = ApiRequest {
        method: "GET".into(),
        host: ApiHost::Drive,
        path: "/drive/v1/tasks".into(),
        segments: vec![task_id.to_owned()],
        query: vec![],
        headers: vec![],
        body: None,
    };
    match send_bounded(transport, request).await {
        Ok(response) => {
            let class = status_class(response.status);
            let (phase, params_file_ids, file_id, file_name) =
                if (200..300).contains(&response.status) {
                    task_field_summary(Some(&response.body))
                } else {
                    ("missing", false, false, false)
                };
            super::verdict(
                "copy.poll.singular",
                &format!(
                    "attempt={attempt} status_class={class} phase={phase} params_file_ids={params_file_ids} file_id={file_id} file_name={file_name}"
                ),
            );
            is_terminal_phase(phase).then_some(phase)
        }
        Err(reason) => {
            super::verdict(
                "copy.poll.singular",
                &format!("attempt={attempt} FAIL ({reason})"),
            );
            None
        }
    }
}

async fn poll_plural<T: ApiTransport>(
    transport: &Arc<T>,
    task_id: &str,
    attempt: u32,
    stage: &str,
    query: Vec<(String, String)>,
) -> Option<&'static str> {
    let request = ApiRequest {
        method: "GET".into(),
        host: ApiHost::Drive,
        path: "/drive/v1/tasks".into(),
        segments: vec![],
        query,
        headers: vec![],
        body: None,
    };
    match send_bounded(transport, request).await {
        Ok(response) => {
            let class = status_class(response.status);
            let tasks = response.body.get("tasks").and_then(Value::as_array);
            let count = tasks.map_or(0, Vec::len);
            let matched = tasks.and_then(|items| {
                items
                    .iter()
                    .find(|item| item.get("id").and_then(Value::as_str) == Some(task_id))
            });
            let (phase, params_file_ids, file_id, file_name) = task_field_summary(matched);
            super::verdict(
                stage,
                &format!(
                    "attempt={attempt} status_class={class} tasks={count} matched={} phase={phase} params_file_ids={params_file_ids} file_id={file_id} file_name={file_name}",
                    matched.is_some()
                ),
            );
            is_terminal_phase(phase).then_some(phase)
        }
        Err(reason) => {
            super::verdict(stage, &format!("attempt={attempt} FAIL ({reason})"));
            None
        }
    }
}

async fn poll_copy_task<T: ApiTransport>(transport: &Arc<T>, task_id: &str) -> bool {
    let started = Instant::now();
    let mut attempt = 0_u32;
    let id_filter = json!({ "id": { "in": task_id } }).to_string();
    let phase_filter =
        r#"{"phase":{"in":"PHASE_TYPE_RUNNING,PHASE_TYPE_ERROR,PHASE_TYPE_COMPLETE,PHASE_TYPE_PENDING"}}"#
            .to_owned();

    loop {
        attempt += 1;
        let p_singular = poll_singular(transport, task_id, attempt).await;
        let p_plural_id = poll_plural(
            transport,
            task_id,
            attempt,
            "copy.poll.plural_id",
            vec![
                ("type".to_owned(), String::new()),
                ("filters".to_owned(), id_filter.clone()),
                ("with".to_owned(), "file_ids".to_owned()),
            ],
        )
        .await;
        let p_plural_phase = poll_plural(
            transport,
            task_id,
            attempt,
            "copy.poll.plural_phase",
            vec![
                ("type".to_owned(), String::new()),
                ("limit".to_owned(), "100".to_owned()),
                ("filters".to_owned(), phase_filter.clone()),
            ],
        )
        .await;

        if let Some(terminal) = p_singular.or(p_plural_id).or(p_plural_phase) {
            super::verdict("copy.poll", &format!("PASS terminal={terminal}"));
            return terminal == "PHASE_TYPE_COMPLETE";
        }
        let elapsed = started.elapsed();
        if elapsed >= POLL_BUDGET {
            super::verdict("copy.poll", "FAIL (budget-exhausted)");
            return false;
        }
        let sleep_for = POLL_INTERVAL.min(POLL_BUDGET - elapsed);
        tokio::time::sleep(sleep_for).await;
    }
}

async fn verify_target_children<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    target_id: &EntryId,
) -> bool {
    let query = DriveListQuery {
        parent_id: Some(target_id.clone()),
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        folders_first: false,
        filter_category: FilterCategory::All,
        cursor: None,
    };
    let outcome = match run_bounded(CONTROL_TIMEOUT, drive.list_directory(scope, &query)).await {
        Ok(Ok(page)) => {
            let count = page.items.len();
            let exact_name_match = page
                .items
                .iter()
                .filter(|item| item.name == FIXTURE_FILE_NAME)
                .count()
                == 1;
            let status = if exact_name_match { "PASS" } else { "FAIL" };
            format!("{status} count={count} exact_name_match={exact_name_match}")
        }
        Ok(Err(error)) => format!("FAIL ({error:?})"),
        Err(()) => "FAIL (timeout)".to_owned(),
    };
    super::verdict("copy.target.list", &outcome);
    outcome.starts_with("PASS")
}

pub(crate) async fn run_copy_check<T: ApiTransport + 'static>(
    scope: &AccountScope,
    drive: &PikPakDrive<Arc<T>>,
    transport: Arc<T>,
) -> bool {
    let Some(nonce) = random_nonce() else {
        super::verdict("copy.fixtures", "FAIL (random-source)");
        return false;
    };
    let root_name = format!("p03_copy_probe_{nonce:032x}");
    let Some(root) = create_fixture(drive, scope, None, &root_name, "copy.root.create").await
    else {
        super::verdict(
            "copy.cleanup.note",
            "no mutation attempted; inspect root for a leftover p03_copy_probe_ folder",
        );
        return false;
    };

    let target = create_fixture(
        drive,
        scope,
        Some(&root.id),
        TARGET_FOLDER_NAME,
        "copy.target.create",
    )
    .await;

    let uploaded = if target.is_some() {
        match build_live_upload(Arc::clone(&transport), "live-copy-h") {
            Some(upload) => {
                let payload = fixture_payload(nonce);
                let receipt = run_whole(
                    &upload,
                    scope,
                    &root.id,
                    &payload,
                    FIXTURE_FILE_NAME.to_owned(),
                    OperationId(format!("live-copy-upload-{nonce:032x}")),
                )
                .await;
                let verdict_str = if receipt.is_some() {
                    format!("PASS bytes={}", payload.len())
                } else {
                    "FAIL (whole-upload-failed)".to_owned()
                };
                super::verdict("copy.upload", &verdict_str);
                receipt
            }
            None => {
                super::verdict("copy.upload", "FAIL (oss-init)");
                None
            }
        }
    } else {
        super::verdict("copy.upload", "BLOCKED (target-create-failed)");
        None
    };

    let task_id = match (&target, &uploaded) {
        (Some(target_entry), Some(receipt)) => {
            submit_batch_copy(&transport, &receipt.remote_entry_id, &target_entry.id).await
        }
        _ => {
            super::verdict("copy.batch_copy", "BLOCKED (fixture-setup-failed)");
            None
        }
    };

    let poll_ok = if let Some(tid) = &task_id {
        poll_copy_task(&transport, tid).await
    } else {
        super::verdict("copy.poll", "BLOCKED (no-task-id)");
        false
    };

    let list_ok = match (&target, &task_id) {
        (Some(target_entry), Some(_)) => {
            verify_target_children(drive, scope, &target_entry.id).await
        }
        _ => {
            super::verdict("copy.target.list", "BLOCKED (no-task-id)");
            false
        }
    };

    // Recoverable cleanup only: move the root probe folder to trash (no purge).
    let cleanup_ok = trash_folder(drive, scope, &root.id, "copy.cleanup.trash").await;
    if !cleanup_ok {
        super::verdict(
            "copy.cleanup.note",
            "inspect root for a leftover p03_copy_probe_ folder",
        );
    }

    target.is_some() && uploaded.is_some() && task_id.is_some() && poll_ok && list_ok && cleanup_ok
}

// Tar-only live_check mode (gated by MYPIKPAK_LIVE=1 + MYPIKPAK_LIVE_TAR=1).
// Verifies the DRV-11 pack/unpack semantics live on ONE dedicated fixture: a
// fresh, randomly named root folder holding one tiny uploaded text file.
// Sequence: create → upload → list child → POST /files/pack → read back the
// raw entry JSON (expect drive#file, `*.tar`, params.tar_file_unpack = "1") →
// POST /files/unpack → read back (expect drive#folder again, child restored) →
// purge-style cleanup (single-id trash move, then one single-id permanent
// delete). The only ID ever mutated is the one returned by this run's create;
// there is no name lookup, no external ID input and no replay of a write
// submission. Raw transport calls print sanitized status numbers and fixed
// field labels only — never tokens, ids, names or response text.

use std::sync::Arc;
use std::time::Duration;

use mypikpak_core::{drive::DriveRemote, trash::TrashRemote};
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, DriveListQuery, EntryId, EntryKind, FilterCategory,
        FolderCreateOutcome, MutationOutcome, SortDirection, SortField,
    },
    session::AccountScope,
    transfers::OperationId,
};
use mypikpak_provider_pikpak::{ApiHost, ApiRequest, ApiTransport, PikPakDrive};
use serde_json::{Value, json};

use super::upload::{
    CLEANUP_TIMEOUT, CONTROL_TIMEOUT, LiveUpload, build_live_upload, field_kind, run_bounded,
    run_whole,
};

/// Pack/unpack are synchronous conversions server-side (DRV-11 hypothesis);
/// the bound only guards against a hung connection, never against slowness.
const ACTION_TIMEOUT: Duration = Duration::from_secs(90);
const FIXTURE_FILE_NAME: &str = "tar-fixture.txt";
const FIXTURE_LEN: usize = 64;

fn random_nonce() -> Option<u128> {
    let mut bytes = [0_u8; 16];
    getrandom::getrandom(&mut bytes).ok()?;
    Some(u128::from_le_bytes(bytes))
}

fn fixture_payload() -> Vec<u8> {
    (0_u32..FIXTURE_LEN as u32)
        .map(|index| b'A' + (index % 26) as u8)
        .collect()
}

fn is_single_success(results: &[BatchItemResult], id: &EntryId) -> bool {
    matches!(
        results,
        [result] if result.entry_id == *id && result.outcome == MutationOutcome::Succeeded
    )
}

/// Only a `Created` answer is accepted. Conflicts, errors and timeouts are
/// never resolved by looking the name up, so no existing object can be adopted
/// (same discipline as the purge mode).
async fn create_fixture<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    name: &str,
) -> Option<DriveEntry> {
    let failure = match run_bounded(CONTROL_TIMEOUT, drive.create_folder(scope, None, name)).await {
        Ok(Ok(FolderCreateOutcome::Created(entry))) => {
            if !entry.id.0.trim().is_empty()
                && entry.kind == EntryKind::Folder
                && entry.name == name
            {
                super::verdict("tar.folder.create", "PASS");
                return Some(entry);
            }
            "FAIL (invalid-created-entry)".to_owned()
        }
        Ok(Ok(FolderCreateOutcome::NameConflict { .. })) => "FAIL (unexpected-conflict)".to_owned(),
        Ok(Err(error)) => format!("FAIL ({error:?})"),
        Err(_) => "FAIL (timeout)".to_owned(),
    };
    super::verdict("tar.folder.create", &failure);
    super::verdict(
        "tar.cleanup.note",
        "no mutation attempted; inspect root for a leftover P02-tar test folder",
    );
    None
}

async fn upload_fixture<T: ApiTransport + 'static>(
    upload: &LiveUpload<T>,
    scope: &AccountScope,
    folder_id: &EntryId,
    nonce: u128,
) -> bool {
    let payload = fixture_payload();
    let uploaded = run_whole(
        upload,
        scope,
        folder_id,
        &payload,
        FIXTURE_FILE_NAME.to_owned(),
        OperationId(format!("live-tar-upload-{nonce:032x}")),
    )
    .await
    .is_some();
    let outcome = if uploaded {
        format!("PASS bytes={}", payload.len())
    } else {
        "FAIL (whole-upload-failed)".to_owned()
    };
    super::verdict("tar.upload", &outcome);
    uploaded
}

async fn list_children<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    folder_id: &EntryId,
) -> Result<Vec<DriveEntry>, &'static str> {
    let query = DriveListQuery {
        parent_id: Some(folder_id.clone()),
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        folders_first: false,
        filter_category: FilterCategory::All,
        cursor: None,
    };
    match run_bounded(CONTROL_TIMEOUT, drive.list_directory(scope, &query)).await {
        Ok(Ok(page)) => Ok(page.items),
        Ok(Err(_)) => Err("list-error"),
        Err(()) => Err("timeout"),
    }
}

/// Lists the fixture folder and requires exactly the uploaded file to be
/// present (by code-authored name). A failed listing never re-lists.
async fn verify_child<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    folder_id: &EntryId,
    stage: &str,
) -> bool {
    let outcome = match list_children(drive, scope, folder_id).await {
        Ok(items) => {
            let matched = items
                .iter()
                .any(|item| item.kind == EntryKind::File && item.name == FIXTURE_FILE_NAME);
            if matched {
                format!("PASS items={} matched=true", items.len())
            } else {
                format!("FAIL (fixture-not-found items={})", items.len())
            }
        }
        Err(label) => format!("FAIL ({label})"),
    };
    super::verdict(stage, &outcome);
    outcome.starts_with("PASS")
}

/// One raw write submission, never replayed: an error, timeout or non-2xx is
/// recorded and the flow moves on to cleanup instead of guessing a new state.
async fn submit_action<T: ApiTransport>(
    transport: &Arc<T>,
    path: &str,
    folder_id: &EntryId,
    stage: &str,
) -> bool {
    let request = ApiRequest {
        method: "POST".into(),
        host: ApiHost::Drive,
        path: path.into(),
        segments: vec![],
        query: vec![],
        headers: vec![],
        body: Some(json!({ "folderId": folder_id.0.clone() })),
    };
    let failure = match tokio::time::timeout(ACTION_TIMEOUT, transport.send(request)).await {
        Ok(Ok(response)) if (200..300).contains(&response.status) => {
            super::verdict(stage, &format!("PASS status={}", response.status));
            return true;
        }
        Ok(Ok(response)) => format!("FAIL status={}", response.status),
        Ok(Err(_)) => "FAIL (transport-error)".to_owned(),
        Err(_) => "FAIL (timeout)".to_owned(),
    };
    super::verdict(stage, &failure);
    false
}

async fn fetch_entry_json<T: ApiTransport>(
    transport: &Arc<T>,
    folder_id: &EntryId,
    stage: &str,
) -> Option<Value> {
    let request = ApiRequest {
        method: "GET".into(),
        host: ApiHost::Drive,
        path: "/drive/v1/files".into(),
        segments: vec![folder_id.0.clone()],
        query: vec![],
        headers: vec![],
        body: None,
    };
    let outcome = match tokio::time::timeout(CONTROL_TIMEOUT, transport.send(request)).await {
        Ok(Ok(response)) if (200..300).contains(&response.status) => Ok(response.body),
        Ok(Ok(response)) => Err(format!("FAIL status={}", response.status)),
        Ok(Err(_)) => Err("FAIL (transport-error)".to_owned()),
        Err(_) => Err("FAIL (timeout)".to_owned()),
    };
    match outcome {
        Ok(body) => Some(body),
        Err(failure) => {
            super::verdict(stage, &failure);
            None
        }
    }
}

fn kind_label(value: Option<&Value>) -> &'static str {
    match value.and_then(Value::as_str) {
        Some("drive#file") => "file",
        Some("drive#folder") => "folder",
        Some(_) => "other-string",
        None => field_kind(value),
    }
}

fn tar_flag_label(body: &Value) -> &'static str {
    let flag = body
        .get("params")
        .and_then(|params| params.get("tar_file_unpack"));
    match flag {
        Some(Value::String(text)) if text == "1" => "one",
        Some(Value::Number(number)) if number.as_u64() == Some(1) => "one",
        other => field_kind(other),
    }
}

/// Records the three pack expectations as one verdict with fixed labels: the
/// entry turned into a file, its name carries the `.tar` suffix and the
/// `tar_file_unpack` param reads "1". Mismatches never abort the run.
async fn verify_pack_readback<T: ApiTransport>(transport: &Arc<T>, folder_id: &EntryId) -> bool {
    let stage = "tar.pack.readback";
    let Some(body) = fetch_entry_json(transport, folder_id, stage).await else {
        return false;
    };
    let kind = kind_label(body.get("kind"));
    let tar_name = body
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|name| name.to_ascii_lowercase().ends_with(".tar"));
    let flag = tar_flag_label(&body);
    let ok = kind == "file" && tar_name && flag == "one";
    super::verdict(
        stage,
        &format!(
            "{} kind={kind} name_tar={tar_name} tar_flag={flag}",
            if ok { "PASS" } else { "FAIL" }
        ),
    );
    ok
}

async fn verify_unpack_readback<T: ApiTransport>(transport: &Arc<T>, folder_id: &EntryId) -> bool {
    let stage = "tar.unpack.readback";
    let Some(body) = fetch_entry_json(transport, folder_id, stage).await else {
        return false;
    };
    let kind = kind_label(body.get("kind"));
    let ok = kind == "folder";
    super::verdict(
        stage,
        &format!("{} kind={kind}", if ok { "PASS" } else { "FAIL" }),
    );
    ok
}

/// Purge-style cleanup for the single fixture ID: verified recoverable trash
/// move first, then one permanent-delete submission; each accepts only a
/// single-success answer for this exact ID and neither is ever replayed.
async fn cleanup_fixture<T: ApiTransport>(
    drive: &PikPakDrive<Arc<T>>,
    scope: &AccountScope,
    folder_id: &EntryId,
) -> bool {
    let moved = match run_bounded(
        CLEANUP_TIMEOUT,
        drive.move_to_trash(scope, std::slice::from_ref(folder_id)),
    )
    .await
    {
        Ok(Ok(results)) if is_single_success(&results, folder_id) => {
            super::verdict("tar.cleanup.trash", "PASS");
            true
        }
        Ok(Ok(results)) => {
            super::verdict(
                "tar.cleanup.trash",
                &format!("FAIL (unverified-result items={})", results.len()),
            );
            false
        }
        Ok(Err(error)) => {
            super::verdict("tar.cleanup.trash", &format!("FAIL ({error:?})"));
            false
        }
        Err(()) => {
            super::verdict("tar.cleanup.trash", "FAIL (timeout)");
            false
        }
    };
    if !moved {
        return false;
    }
    match run_bounded(
        CLEANUP_TIMEOUT,
        drive.delete_permanently(scope, std::slice::from_ref(folder_id)),
    )
    .await
    {
        Ok(Ok(results)) if is_single_success(&results, folder_id) => {
            super::verdict("tar.cleanup.delete", "PASS");
            true
        }
        Ok(Ok(results)) => {
            super::verdict(
                "tar.cleanup.delete",
                &format!("FAIL (unverified-result items={})", results.len()),
            );
            false
        }
        Ok(Err(error)) => {
            super::verdict("tar.cleanup.delete", &format!("FAIL ({error:?})"));
            false
        }
        Err(()) => {
            super::verdict("tar.cleanup.delete", "FAIL (timeout)");
            false
        }
    }
}

pub(crate) async fn run_tar_check<T: ApiTransport + 'static>(
    scope: &AccountScope,
    drive: &PikPakDrive<Arc<T>>,
    transport: Arc<T>,
) -> bool {
    let Some(nonce) = random_nonce() else {
        super::verdict("tar.fixtures", "FAIL (random-source)");
        return false;
    };
    let name = format!("P02-tar-{nonce:032x}");
    let Some(fixture) = create_fixture(drive, scope, &name).await else {
        return false;
    };
    let folder_id = &fixture.id;

    // Every stage below records its own verdict; a failure never skips the
    // cleanup of the already-created fixture.
    let upload_ok = match build_live_upload(Arc::clone(&transport), "live-tar-h") {
        Some(upload) => upload_fixture(&upload, scope, folder_id, nonce).await,
        None => false,
    };
    let child_ok = if upload_ok {
        verify_child(drive, scope, folder_id, "tar.child.list").await
    } else {
        super::verdict("tar.child.list", "BLOCKED (upload-failed)");
        false
    };
    let pack_ok = if child_ok {
        submit_action(&transport, "/drive/v1/files/pack", folder_id, "tar.pack").await
    } else {
        super::verdict("tar.pack", "BLOCKED (no-child-fixture)");
        false
    };
    let pack_readback_ok = if pack_ok {
        verify_pack_readback(&transport, folder_id).await
    } else {
        super::verdict("tar.pack.readback", "BLOCKED (pack-failed)");
        false
    };
    // Unpack is the reversal path and is also the restore route for a fixture
    // whose pack 2xx-ed but read back unexpected; it runs on pack 2xx alone.
    let unpack_ok = if pack_ok {
        submit_action(
            &transport,
            "/drive/v1/files/unpack",
            folder_id,
            "tar.unpack",
        )
        .await
    } else {
        super::verdict("tar.unpack", "BLOCKED (pack-failed)");
        false
    };
    let unpack_readback_ok = if unpack_ok {
        verify_unpack_readback(&transport, folder_id).await
    } else {
        super::verdict("tar.unpack.readback", "BLOCKED (unpack-failed)");
        false
    };
    let restored_ok = if unpack_ok {
        verify_child(drive, scope, folder_id, "tar.child.restore").await
    } else {
        super::verdict("tar.child.restore", "BLOCKED (unpack-failed)");
        false
    };
    let verified = upload_ok
        && child_ok
        && pack_ok
        && pack_readback_ok
        && unpack_ok
        && unpack_readback_ok
        && restored_ok;
    let cleanup_ok = cleanup_fixture(drive, scope, folder_id).await;
    if !cleanup_ok {
        super::verdict(
            "tar.cleanup.note",
            "inspect root and trash for the P02-tar test folder",
        );
    }
    verified && cleanup_ok
}

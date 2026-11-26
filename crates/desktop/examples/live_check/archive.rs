// Archive-only live_check mode (gated by MYPIKPAK_LIVE=1 + MYPIKPAK_LIVE_ARCHIVE=1).
// Uploads a local synthetic ZIP via PikPakUpload, exercises PikPakArchive
// (ARC-01..03 default-destination route, then ARC-B1..B3 + ARC-B5 targeted route),
// verifies output via DriveRemote, and performs recoverable trash cleanup on exit.

use std::{
    env,
    ffi::OsStr,
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use mypikpak_core::{
    cloud::ports::{ArchiveListRequest, ArchivePage, ArchiveRemote, ExtractRequest},
    drive::DriveRemote,
};
use mypikpak_domain::{
    cloud::ArchiveExtractState,
    drive::{
        DriveListQuery, EntryId, EntryKind, FilterCategory, FolderCreateOutcome, SortDirection,
        SortField,
    },
    error::DomainError,
    session::AccountScope,
    transfers::OperationId,
};
use mypikpak_provider_pikpak::{ApiTransport, PikPakArchive, PikPakDrive, WHOLE_UPLOAD_MAX_BYTES};

#[path = "archive_diag.rs"]
mod archive_diag;

use archive_diag::ArchiveDiagTransport;

use super::upload::{
    CONTROL_TIMEOUT, build_live_upload, run_bounded, run_whole, trash_folder, unix_secs,
};

const EXTRACT_POLL_TIMEOUT: Duration = Duration::from_secs(120);
const EXTRACT_POLL_INTERVAL: Duration = Duration::from_secs(2);
const REOPEN_TIMEOUT: Duration = Duration::from_secs(35);
const REOPEN_INTERVAL: Duration = Duration::from_secs(2);

/// Validates and reads `MYPIKPAK_LIVE_ARCHIVE_ZIP` before any auth refresh or network call.
/// Never prints the local file path.
pub(crate) fn prepare_zip_input() -> Option<Vec<u8>> {
    let Some(raw_path) = env::var_os("MYPIKPAK_LIVE_ARCHIVE_ZIP") else {
        super::verdict(
            "archive.input",
            "FAIL (missing-env MYPIKPAK_LIVE_ARCHIVE_ZIP)",
        );
        return None;
    };
    if raw_path.is_empty() {
        super::verdict(
            "archive.input",
            "FAIL (empty-env MYPIKPAK_LIVE_ARCHIVE_ZIP)",
        );
        return None;
    }
    let path = PathBuf::from(raw_path);
    if !path
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        super::verdict("archive.input", "FAIL (invalid-extension)");
        return None;
    }
    let metadata = match fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(_) => {
            super::verdict("archive.input", "FAIL (unavailable)");
            return None;
        }
    };
    if !metadata.is_file() {
        super::verdict("archive.input", "FAIL (not-a-file)");
        return None;
    }
    let meta_len = metadata.len();
    if meta_len == 0 {
        super::verdict("archive.input", "FAIL (empty-file)");
        return None;
    }
    if meta_len > WHOLE_UPLOAD_MAX_BYTES {
        super::verdict("archive.input", "FAIL (exceeds-whole-limit)");
        return None;
    }
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(_) => {
            super::verdict("archive.input", "FAIL (read-error)");
            return None;
        }
    };
    if bytes.is_empty() || (bytes.len() as u64) > WHOLE_UPLOAD_MAX_BYTES {
        super::verdict("archive.input", "FAIL (invalid-size)");
        return None;
    }
    super::verdict("archive.input", &format!("PASS bytes={}", bytes.len()));
    Some(bytes)
}

fn random_nonce() -> Option<u64> {
    let mut buf = [0_u8; 8];
    getrandom::getrandom(&mut buf).ok()?;
    Some(u64::from_le_bytes(buf))
}

async fn poll_extract<T: ApiTransport>(
    archive: &PikPakArchive<ArchiveDiagTransport<T>>,
    scope: &AccountScope,
    operation: &OperationId,
    stage: &str,
) -> bool {
    let deadline = Instant::now() + EXTRACT_POLL_TIMEOUT;
    let mut polls = 0_u32;
    loop {
        polls += 1;
        match run_bounded(
            CONTROL_TIMEOUT,
            archive.get_extract_status(scope, operation),
        )
        .await
        {
            Ok(Ok(status)) => match status.state {
                ArchiveExtractState::Extracting => {
                    if Instant::now() >= deadline {
                        super::verdict(stage, &format!("FAIL (poll-timeout polls={polls})"));
                        return false;
                    }
                    tokio::time::sleep(EXTRACT_POLL_INTERVAL).await;
                }
                ArchiveExtractState::Completed => {
                    super::verdict(
                        stage,
                        &format!(
                            "PASS state=Completed completed={} total={} polls={polls}",
                            status.completed_count, status.total_count
                        ),
                    );
                    return true;
                }
                other => {
                    super::verdict(stage, &format!("FAIL (state={other:?} polls={polls})"));
                    return false;
                }
            },
            Ok(Err(error)) => {
                super::verdict(stage, &format!("FAIL ({error:?} polls={polls})"));
                return false;
            }
            Err(()) => {
                super::verdict(stage, &format!("FAIL (timeout polls={polls})"));
                return false;
            }
        }
    }
}

/// Read-only wait for the ARC-B route: the first live run still reported the
/// default destination on a re-open made right after ARC-03 completed. Only
/// `list_entries` is repeated; any error or timeout stops the wait.
async fn poll_reopen<T: ApiTransport>(
    archive: &PikPakArchive<ArchiveDiagTransport<T>>,
    scope: &AccountScope,
    archive_id: &str,
) -> Option<ArchivePage> {
    let deadline = Instant::now() + REOPEN_TIMEOUT;
    let mut attempts = 0_u32;
    loop {
        attempts += 1;
        let remaining = deadline.saturating_duration_since(Instant::now());
        let result = run_bounded(
            CONTROL_TIMEOUT.min(remaining),
            archive.list_entries(
                scope,
                ArchiveListRequest {
                    archive_file_id: archive_id.to_owned(),
                    inner_path: String::new(),
                    cursor: None,
                    password: None,
                },
            ),
        )
        .await;
        let page = match result {
            Ok(Ok(page)) => page,
            Ok(Err(error)) => {
                super::verdict(
                    "archive.list.reopen",
                    &format!("FAIL ({error:?} attempts={attempts})"),
                );
                return None;
            }
            Err(()) => {
                super::verdict(
                    "archive.list.reopen",
                    &format!("FAIL (timeout attempts={attempts})"),
                );
                return None;
            }
        };
        super::verdict(
            "archive.list.reopen.poll",
            &format!(
                "attempt={attempts} entries={} default_dest={}",
                page.entries.len(),
                page.uses_default_destination
            ),
        );
        if !page.uses_default_destination {
            return Some(page);
        }
        if deadline.saturating_duration_since(Instant::now()) <= REOPEN_INTERVAL {
            super::verdict(
                "archive.list.reopen",
                &format!("FAIL (expected-nondefault-route attempts={attempts})"),
            );
            return None;
        }
        tokio::time::sleep(REOPEN_INTERVAL).await;
    }
}

async fn run_archive_scenario<T: ApiTransport + 'static>(
    scope: &AccountScope,
    drive: &PikPakDrive<Arc<T>>,
    transport: Arc<T>,
    parent_id: &EntryId,
    zip_bytes: Vec<u8>,
    suffix: &str,
    default_submitted: &mut bool,
) -> bool {
    let child_name = format!("target-{suffix}");
    let child_id = match run_bounded(
        CONTROL_TIMEOUT,
        drive.create_folder(scope, Some(parent_id), &child_name),
    )
    .await
    {
        Ok(Ok(FolderCreateOutcome::Created(entry))) => {
            super::verdict("archive.child.create", "PASS");
            entry.id
        }
        Ok(Ok(FolderCreateOutcome::NameConflict { .. })) => {
            super::verdict("archive.child.create", "FAIL (unexpected-conflict)");
            return false;
        }
        Ok(Err(error)) => {
            super::verdict("archive.child.create", &format!("FAIL ({error:?})"));
            return false;
        }
        Err(()) => {
            super::verdict("archive.child.create", "FAIL (timeout)");
            return false;
        }
    };

    let Some(upload) = build_live_upload(Arc::clone(&transport), "live-archive-h") else {
        return false;
    };
    let Some(receipt) = run_whole(
        &upload,
        scope,
        parent_id,
        &zip_bytes,
        format!("archive-{suffix}.zip"),
        OperationId(format!("live-archive-upload-{suffix}")),
    )
    .await
    else {
        return false;
    };
    let archive_id = receipt.remote_entry_id.0;

    let archive = PikPakArchive::new(ArchiveDiagTransport::new(transport));

    // 1. Initial listing: expect default route (ARC-01) and non-empty safe root entries.
    let initial_page = match run_bounded(
        CONTROL_TIMEOUT,
        archive.list_entries(
            scope,
            ArchiveListRequest {
                archive_file_id: archive_id.clone(),
                inner_path: String::new(),
                cursor: None,
                password: None,
            },
        ),
    )
    .await
    {
        Ok(Ok(page)) => page,
        Ok(Err(error)) => {
            super::verdict("archive.list.initial", &format!("FAIL ({error:?})"));
            return false;
        }
        Err(()) => {
            super::verdict("archive.list.initial", "FAIL (timeout)");
            return false;
        }
    };
    if !initial_page.uses_default_destination {
        super::verdict(
            "archive.list.initial",
            "FAIL (expected-default-destination)",
        );
        return false;
    }
    if initial_page.entries.is_empty() {
        super::verdict("archive.list.initial", "FAIL (empty-root)");
        return false;
    }
    let Some(picked) = initial_page
        .entries
        .iter()
        .find(|entry| !entry.is_directory && !entry.path.is_empty())
    else {
        super::verdict("archive.list.initial", "FAIL (no-file-in-root)");
        return false;
    };
    let expected_path = picked.path.clone();
    super::verdict(
        "archive.list.initial",
        &format!(
            "PASS entries={} default_dest={} picked_is_file=true",
            initial_page.entries.len(),
            initial_page.uses_default_destination
        ),
    );

    // 2. Submit ARC-02 with target None exactly once (never replay on ambiguity).
    let op_default = OperationId(format!("live-archive-extract-default-{suffix}"));
    *default_submitted = true;
    match run_bounded(
        CONTROL_TIMEOUT,
        archive.start_extract(
            scope,
            ExtractRequest {
                operation: op_default.clone(),
                archive_file_id: archive_id.clone(),
                target_folder_id: None,
                selected_paths: vec![expected_path.clone()],
                password: None,
            },
        ),
    )
    .await
    {
        Ok(Ok(extract_receipt)) if !extract_receipt.extract_id.is_empty() => {
            super::verdict("archive.extract.default.submit", "PASS");
        }
        Ok(Ok(_)) => {
            super::verdict("archive.extract.default.submit", "FAIL (empty-extract-id)");
            return false;
        }
        Ok(Err(error)) => {
            super::verdict(
                "archive.extract.default.submit",
                &format!("FAIL ({error:?})"),
            );
            return false;
        }
        Err(()) => {
            super::verdict("archive.extract.default.submit", "FAIL (timeout)");
            return false;
        }
    }
    if !poll_extract(
        &archive,
        scope,
        &op_default,
        "archive.extract.default.status",
    )
    .await
    {
        return false;
    }

    // 3. Re-open same archive: expect non-default ARC-B route and the same file path.
    let Some(reopen_page) = poll_reopen(&archive, scope, &archive_id).await else {
        return false;
    };
    if !reopen_page
        .entries
        .iter()
        .any(|entry| !entry.is_directory && entry.path == expected_path)
    {
        super::verdict("archive.list.reopen", "FAIL (expected-path-missing)");
        return false;
    }
    super::verdict(
        "archive.list.reopen",
        &format!(
            "PASS entries={} default_dest={} matched_file=true",
            reopen_page.entries.len(),
            reopen_page.uses_default_destination
        ),
    );

    // 4. Submit ARC-B5 for that path into child target folder exactly once.
    let op_target = OperationId(format!("live-archive-extract-target-{suffix}"));
    match run_bounded(
        CONTROL_TIMEOUT,
        archive.start_extract(
            scope,
            ExtractRequest {
                operation: op_target.clone(),
                archive_file_id: archive_id,
                target_folder_id: Some(child_id.0.clone()),
                selected_paths: vec![expected_path.clone()],
                password: None,
            },
        ),
    )
    .await
    {
        Ok(Ok(extract_receipt)) if !extract_receipt.extract_id.is_empty() => {
            super::verdict("archive.extract.target.submit", "PASS");
        }
        Ok(Ok(_)) => {
            super::verdict("archive.extract.target.submit", "FAIL (empty-extract-id)");
            return false;
        }
        Ok(Err(error)) => {
            super::verdict(
                "archive.extract.target.submit",
                &format!("FAIL ({error:?})"),
            );
            return false;
        }
        Err(()) => {
            super::verdict("archive.extract.target.submit", "FAIL (timeout)");
            return false;
        }
    }
    if !poll_extract(&archive, scope, &op_target, "archive.extract.target.status").await {
        return false;
    }

    // 5. Verify output via DriveRemote listing in the child target folder.
    let expected_name = expected_path.rsplit('/').next().unwrap_or(&expected_path);
    match run_bounded(
        CONTROL_TIMEOUT,
        drive.list_directory(
            scope,
            &DriveListQuery {
                parent_id: Some(child_id),
                sort_field: SortField::Name,
                sort_direction: SortDirection::Asc,
                folders_first: false,
                filter_category: FilterCategory::All,
                cursor: None,
            },
        ),
    )
    .await
    {
        Ok(Ok(page)) => {
            let matched = page
                .items
                .iter()
                .any(|item| item.kind == EntryKind::File && item.name == expected_name);
            if matched {
                super::verdict(
                    "archive.verify.output",
                    &format!("PASS items={} matched=true", page.items.len()),
                );
                true
            } else {
                super::verdict(
                    "archive.verify.output",
                    &format!("FAIL (output-not-found items={})", page.items.len()),
                );
                false
            }
        }
        Ok(Err(error)) => {
            super::verdict("archive.verify.output", &format!("FAIL ({error:?})"));
            false
        }
        Err(()) => {
            super::verdict("archive.verify.output", "FAIL (timeout)");
            false
        }
    }
}

pub(crate) async fn run_archive_check<T: ApiTransport + 'static>(
    scope: &AccountScope,
    drive: &PikPakDrive<Arc<T>>,
    transport: Arc<T>,
    zip_bytes: Vec<u8>,
) -> bool {
    let Some(nonce) = random_nonce() else {
        super::verdict("archive.fixtures", "FAIL (random-source)");
        return false;
    };
    let stamp = unix_secs();
    let suffix = format!("{stamp}-{nonce:08x}");
    let parent_name = format!("P02-archive-{suffix}");

    let parent_id = match run_bounded(
        CONTROL_TIMEOUT,
        drive.create_folder(scope, None, &parent_name),
    )
    .await
    {
        Ok(Ok(FolderCreateOutcome::Created(entry))) => {
            super::verdict("archive.folder.create", "PASS");
            entry.id
        }
        Ok(Ok(FolderCreateOutcome::NameConflict { .. })) => {
            super::verdict("archive.folder.create", "FAIL (unexpected-conflict)");
            return false;
        }
        Ok(Err(error)) => {
            super::verdict("archive.folder.create", &format!("FAIL ({error:?})"));
            if error == DomainError::MutationUnknown {
                super::verdict(
                    "archive.cleanup.note",
                    &format!("inspect test folder {parent_name}"),
                );
            }
            return false;
        }
        Err(()) => {
            super::verdict("archive.folder.create", "FAIL (timeout)");
            super::verdict(
                "archive.cleanup.note",
                &format!("inspect test folder {parent_name}"),
            );
            return false;
        }
    };

    let mut default_submitted = false;
    let scenario_ok = run_archive_scenario(
        scope,
        drive,
        transport,
        &parent_id,
        zip_bytes,
        &suffix,
        &mut default_submitted,
    )
    .await;

    let cleanup_ok = trash_folder(drive, scope, &parent_id, "archive.cleanup.trash").await;
    if !cleanup_ok {
        super::verdict(
            "archive.cleanup.note",
            &format!("inspect test folder {parent_name}"),
        );
    }
    if default_submitted {
        super::verdict(
            "archive.cleanup.default_note",
            "ARC-02 default-destination output may exist outside test folder; not guessed or deleted",
        );
    }
    scenario_ok && cleanup_ok
}

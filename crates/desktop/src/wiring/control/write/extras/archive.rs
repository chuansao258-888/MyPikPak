//! CLI-R18 `archive list`, `archive status` and `archive unpack` commands.

use mypikpak_core::{
    cloud::{
        ArchiveIssueInput, ArchiveListInput, ArchiveListing, ExtractInput, ExtractStatusView,
        state::{MAX_ARCHIVE_PATHS, MAX_LIST_PAGES},
    },
    drive::resolve::ResolvedPath,
};
use mypikpak_domain::{
    cloud::{ArchiveExtractState, SecretPassword},
    control::{
        ArchiveRow, ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRow,
        ControlSecret, ControlWait,
    },
    drive::EntryKind,
    error::DomainError,
    limits::CONTROL_LIST_DEFAULT_ROWS,
    time::format_rfc3339_utc_ms,
    transfers::OperationId,
};

use super::ExtrasContext;
use crate::wiring::control::{
    areas::Call,
    errors::{fixed_error, to_control_error},
    read::{EventSink, resolve_error_to_control},
};

// reuse-ignore: CLI control handler/adapter for run_archive_list; distinct from run_history_list
pub(super) async fn run_archive_list(
    ctx: &dyn ExtrasContext,
    call: &Call<'_>,
    archive: &str,
    inner: &str,
    password: Option<&ControlSecret>,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let archive_id = match ctx.resolve_for_read(call.session_id, archive).await {
        Ok(ResolvedPath::Entry(entry)) => entry.id.0,
        Ok(ResolvedPath::Root) => {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Usage,
                    "Expected an archive file, not the root folder.",
                    "Pass the path or id of an archive file.",
                )),
                0,
            );
        }
        Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
    };

    let cap = limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let mut cursor: Option<String> = None;
    let mut rows = Vec::new();
    let mut more = false;
    let mut pages = 0usize;

    loop {
        if pages >= MAX_LIST_PAGES {
            more = cursor.is_some();
            break;
        }
        pages += 1;
        let listing = match ctx
            .list_archive(
                call.session_id,
                ArchiveListInput {
                    archive_file_id: archive_id.clone(),
                    inner_path: inner.to_owned(),
                    cursor,
                    password: password.map(|secret| SecretPassword::new(secret.0.clone())),
                },
            )
            .await
        {
            Ok(listing) => listing,
            Err(error) => return (ControlOutcome::Error(map_archive_error(error)), 0),
        };
        for entry in listing.entries {
            if rows.len() >= cap {
                more = true;
                break;
            }
            rows.push(ControlRow::Archive(ArchiveRow {
                path: entry.path,
                folder: entry.is_directory,
                size_bytes: Some(entry.size_bytes),
                modified_at: entry.modified_at_unix_ms.map(format_rfc3339_utc_ms),
            }));
        }
        if more {
            break;
        }
        cursor = listing.next_cursor;
        if cursor.is_none() {
            break;
        }
    }

    crate::wiring::control::write::common::finish_listed(rows, more, sink).await
}

pub(super) async fn run_archive_status(
    ctx: &dyn ExtrasContext,
    call: &Call<'_>,
    operation: &str,
) -> (ControlOutcome, u64) {
    let op_id = OperationId(operation.to_owned());
    let status = match ctx.extract_status(call.session_id, &op_id).await {
        Ok(status) => status,
        Err(error) => return (ControlOutcome::Error(map_archive_error(error)), 0),
    };
    (extract_status_outcome(operation, status), 1)
}

#[allow(clippy::too_many_arguments)]
// reuse-ignore: CLI control handler/adapter for run_unpack; distinct from run
pub(super) async fn run_unpack(
    ctx: &dyn ExtrasContext,
    call: &Call<'_>,
    _request_id: &str,
    dry_run: bool,
    archive: &str,
    folder: Option<&str>,
    inner: &[String],
    password: Option<&ControlSecret>,
    wait: ControlWait,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let archive_entry = match ctx.resolve_for_write(call.session_id, archive).await {
        Ok(ResolvedPath::Entry(entry)) => entry,
        Ok(ResolvedPath::Root) => {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Usage,
                    "Expected an archive file, not the root folder.",
                    "Pass the path or id of an archive file.",
                )),
                0,
            );
        }
        Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
    };
    let archive_id = archive_entry.id.0.clone();

    // F2: always read the first listing page to learn `uses_default_destination`.
    let first_page = match ctx
        .list_archive(
            call.session_id,
            ArchiveListInput {
                archive_file_id: archive_id.clone(),
                inner_path: String::new(),
                cursor: None,
                password: password.map(|secret| SecretPassword::new(secret.0.clone())),
            },
        )
        .await
    {
        Ok(listing) => listing,
        Err(error) => return (ControlOutcome::Error(map_archive_error(error)), 0),
    };

    let target_folder_id = if first_page.uses_default_destination {
        if folder.is_some() {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Usage,
                    "This archive can only be unpacked beside itself.",
                    "Leave out --to, then move the result.",
                )),
                0,
            );
        }
        None
    } else {
        match folder {
            Some(address) => match ctx.resolve_for_write(call.session_id, address).await {
                Ok(ResolvedPath::Root) => {
                    return (
                        ControlOutcome::Error(ControlError::new(
                            ControlErrorCode::Usage,
                            "Choose a folder for this archive.",
                            "Pass --to <folder>.",
                        )),
                        0,
                    );
                }
                Ok(ResolvedPath::Entry(entry)) if entry.kind == EntryKind::Folder => {
                    Some(entry.id.0)
                }
                Ok(ResolvedPath::Entry(_)) => {
                    return (
                        ControlOutcome::Error(ControlError::new(
                            ControlErrorCode::Usage,
                            "The target must be a folder.",
                            "Pass a folder path or id to --to.",
                        )),
                        0,
                    );
                }
                Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
            },
            None => {
                let detail = match ctx.get_entry(call.session_id, &archive_entry.id).await {
                    Ok(detail) => detail,
                    Err(error) => return (ControlOutcome::Error(map_archive_error(error)), 0),
                };
                match detail
                    .location_path
                    .iter()
                    .rev()
                    .find_map(|ancestor| ancestor.id.as_ref())
                {
                    Some(parent_id) => Some(parent_id.0.clone()),
                    None => {
                        return (
                            ControlOutcome::Error(ControlError::new(
                                ControlErrorCode::Usage,
                                "Choose a folder for this archive.",
                                "Pass --to <folder>.",
                            )),
                            0,
                        );
                    }
                }
            }
        }
    };

    // B3: empty `inner` lists every page of the archive first and sends all paths.
    let selected_paths = if inner.is_empty() {
        match list_all_archive_paths_from_first(
            ctx,
            call.session_id,
            &archive_id,
            password,
            first_page,
        )
        .await
        {
            Ok(paths) => paths,
            Err(error) => return (ControlOutcome::Error(error), 0),
        }
    } else if inner.len() > MAX_ARCHIVE_PATHS {
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Usage,
                format!("At most {MAX_ARCHIVE_PATHS} archive paths can be unpacked at once."),
                "Choose fewer paths or unpack a subfolder.",
            )),
            0,
        );
    } else {
        inner.to_vec()
    };

    if selected_paths.is_empty() {
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Usage,
                "The archive contains no entries to unpack.",
                "Choose another archive or specify --only paths.",
            )),
            0,
        );
    }

    if dry_run {
        let rows: Vec<ControlRow> = selected_paths
            .into_iter()
            .map(|path| {
                ControlRow::Archive(ArchiveRow {
                    path,
                    folder: false,
                    size_bytes: None,
                    modified_at: None,
                })
            })
            .collect();
        return super::super::common::finish_written(rows, true, sink).await;
    }

    let operation_id = match ctx
        .issue_extract_operation(
            call.session_id,
            ArchiveIssueInput {
                archive_file_id: archive_id.clone(),
                target_folder_id: target_folder_id.clone(),
                selected_paths: selected_paths.clone(),
            },
        )
        .await
    {
        Ok(id) => id,
        Err(error) => return (ControlOutcome::Error(map_archive_error(error)), 0),
    };

    let start = match ctx
        .start_extract(
            call.session_id,
            ExtractInput {
                operation_id: operation_id.clone(),
                archive_file_id: archive_id,
                target_folder_id,
                selected_paths: selected_paths.clone(),
                password: password.map(|secret| SecretPassword::new(secret.0.clone())),
            },
        )
        .await
    {
        Ok(start) => start,
        Err(error) => return (ControlOutcome::Error(map_archive_error(error)), 0),
    };

    // Never submit a second time after OutcomeUnknown.
    if start.state == ArchiveExtractState::OutcomeUnknown {
        return (
            ControlOutcome::Error(extract_outcome_unknown(&start.operation_id.0)),
            0,
        );
    }
    if start.state == ArchiveExtractState::FailedWrongPassword {
        return (ControlOutcome::Error(wrong_password_error()), 0);
    }
    if matches!(
        start.state,
        ArchiveExtractState::Failed | ArchiveExtractState::FailedCorrupted
    ) {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Failed)),
            0,
        );
    }
    if start.state == ArchiveExtractState::Completed {
        return (
            ControlOutcome::Data(ControlData::Job {
                id: start.operation_id.0,
                rows: selected_paths.len() as u64,
                more: false,
            }),
            selected_paths.len() as u64,
        );
    }

    // B3: even with Queued, the app follows status until unpacking ends and keeps the gauge up.
    if wait == ControlWait::Queued {
        ctx.watch_extract(
            call.session_id.to_owned(),
            call.account_scope.to_owned(),
            start.operation_id.clone(),
        );
        return (
            ControlOutcome::Data(ControlData::Job {
                id: start.operation_id.0,
                rows: selected_paths.len() as u64,
                more: true,
            }),
            selected_paths.len() as u64,
        );
    }

    loop {
        ctx.poll_wait().await;
        let status = match ctx
            .extract_status(call.session_id, &start.operation_id)
            .await
        {
            Ok(status) => status,
            Err(error) => return (ControlOutcome::Error(map_archive_error(error)), 0),
        };
        if status.state == ArchiveExtractState::Extracting {
            continue;
        }
        let rows = status.completed_count as u64;
        return (extract_status_outcome(&start.operation_id.0, status), rows);
    }
}

// reuse-ignore: CLI control handler/adapter for list_all_archive_paths_from_first; distinct from list_entries
async fn list_all_archive_paths_from_first(
    ctx: &dyn ExtrasContext,
    session_id: &str,
    archive_file_id: &str,
    password: Option<&ControlSecret>,
    first_page: ArchiveListing,
) -> Result<Vec<String>, ControlError> {
    let mut paths = Vec::new();
    let mut pages = 1usize;
    let mut current = first_page;
    loop {
        for entry in current.entries {
            paths.push(entry.path);
            if paths.len() > MAX_ARCHIVE_PATHS {
                return Err(ControlError::new(
                    ControlErrorCode::Usage,
                    format!("At most {MAX_ARCHIVE_PATHS} archive paths can be unpacked at once."),
                    "Choose fewer paths with --only.",
                ));
            }
        }
        let Some(cursor) = current.next_cursor else {
            break;
        };
        if pages >= MAX_LIST_PAGES {
            return Err(ControlError::new(
                ControlErrorCode::Usage,
                format!("The archive listing exceeded {MAX_LIST_PAGES} pages."),
                "Unpack selected paths with --only.",
            ));
        }
        pages += 1;
        current = ctx
            .list_archive(
                session_id,
                ArchiveListInput {
                    archive_file_id: archive_file_id.to_owned(),
                    inner_path: String::new(),
                    cursor: Some(cursor),
                    password: password.map(|secret| SecretPassword::new(secret.0.clone())),
                },
            )
            .await
            .map_err(map_archive_error)?;
    }
    Ok(paths)
}

fn map_archive_error(error: DomainError) -> ControlError {
    match error {
        DomainError::ArchivePasswordIncorrect => wrong_password_error(),
        DomainError::ArchivePasswordRequired => ControlError::new(
            ControlErrorCode::Usage,
            "This archive requires a password.",
            "Pass --password-stdin and try again.",
        ),
        other => to_control_error(other),
    }
}

fn wrong_password_error() -> ControlError {
    ControlError::new(
        ControlErrorCode::Usage,
        "The archive password is incorrect.",
        "Run the command again with the right password.",
    )
}

fn extract_outcome_unknown(operation: &str) -> ControlError {
    let mut error = ControlError::new(
        ControlErrorCode::OutcomeUnknown,
        "The outcome of this unpack operation is unknown.",
        "Check `archive status` or the target folder before trying again.",
    );
    error.details.push(operation.to_owned());
    error
}

// reuse-ignore: CLI control handler/adapter for extract_status_outcome; distinct from ArchiveExtractState
fn extract_status_outcome(operation: &str, status: ExtractStatusView) -> ControlOutcome {
    match status.state {
        ArchiveExtractState::Completed => ControlOutcome::Data(ControlData::Job {
            id: operation.to_owned(),
            rows: status.completed_count as u64,
            more: false,
        }),
        ArchiveExtractState::Extracting => ControlOutcome::Data(ControlData::Job {
            id: operation.to_owned(),
            rows: status.completed_count as u64,
            more: true,
        }),
        ArchiveExtractState::FailedWrongPassword => ControlOutcome::Error(wrong_password_error()),
        ArchiveExtractState::FailedCorrupted | ArchiveExtractState::Failed => {
            ControlOutcome::Error(fixed_error(ControlErrorCode::Failed))
        }
        ArchiveExtractState::OutcomeUnknown => {
            ControlOutcome::Error(extract_outcome_unknown(operation))
        }
    }
}

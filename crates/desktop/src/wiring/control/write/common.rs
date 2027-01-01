//! Shared helpers for control write areas (CLI-R8, B1).

use std::sync::Arc;

use mypikpak_core::{
    drive::{
        DriveService,
        resolve::{PathResolver, ResolveError, ResolvedPath, WriteFolderCache},
    },
    search::SearchService,
};
use mypikpak_domain::control::{
    ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRow, ItemRow,
};

use crate::wiring::control::{
    errors::fixed_error,
    read::{BoxFuture, EventSink, emit_rows_in_chunks},
};

// reuse-ignore: CLI control handler/adapter for resolve_for_read; distinct from resolve_for_read
pub(super) fn resolve_for_read<'a>(
    drive: &Arc<DriveService>,
    search: &Arc<SearchService>,
    session_id: &str,
    address: &str,
) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
    let drive = Arc::clone(drive);
    let search = Arc::clone(search);
    let session_id = session_id.to_owned();
    let address = address.to_owned();
    Box::pin(async move {
        PathResolver {
            drive: drive.as_ref(),
            search: search.as_ref(),
        }
        .for_read(&session_id, &address)
        .await
    })
}

// reuse-ignore: CLI control handler/adapter for resolve_for_write; distinct from resolve_for_write
pub(super) fn resolve_for_write<'a>(
    drive: &Arc<DriveService>,
    search: &Arc<SearchService>,
    session_id: &str,
    address: &str,
) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
    let drive = Arc::clone(drive);
    let search = Arc::clone(search);
    let session_id = session_id.to_owned();
    let address = address.to_owned();
    Box::pin(async move {
        PathResolver {
            drive: drive.as_ref(),
            search: search.as_ref(),
        }
        .for_write(&session_id, &address)
        .await
    })
}

// reuse-ignore: CLI control handler/adapter for resolve_folder_id; distinct from resolve_for_write
pub(super) fn resolve_folder_id<'a>(
    drive: &Arc<DriveService>,
    search: &Arc<SearchService>,
    session_id: &str,
    folder: &str,
) -> BoxFuture<'a, Result<Option<mypikpak_domain::drive::EntryId>, ResolveError>> {
    let drive = Arc::clone(drive);
    let search = Arc::clone(search);
    let session_id = session_id.to_owned();
    let folder = folder.to_owned();
    Box::pin(async move {
        match (PathResolver {
            drive: drive.as_ref(),
            search: search.as_ref(),
        })
        .for_write(&session_id, &folder)
        .await?
        {
            ResolvedPath::Root => Ok(None),
            ResolvedPath::Entry(entry)
                if entry.kind == mypikpak_domain::drive::EntryKind::Folder =>
            {
                Ok(Some(entry.id))
            }
            ResolvedPath::Entry(_) => Err(ResolveError::InvalidAddress),
        }
    })
}

// reuse-ignore: CLI control handler/adapter for resolve_for_write_cached; distinct from resolve_for_write_cached
pub(super) fn resolve_for_write_cached<'a>(
    drive: &'a DriveService,
    search: &'a SearchService,
    session_id: &'a str,
    address: &'a str,
    cache: &'a mut WriteFolderCache,
) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
    Box::pin(async move {
        PathResolver { drive, search }
            .for_write_cached(session_id, address, cache)
            .await
    })
}

/// Usage error for a batch that exceeds a service or CLI limit (B1).
pub(super) fn limit_error(max: usize) -> ControlError {
    ControlError::new(
        ControlErrorCode::Usage,
        format!("At most {max} items are allowed."),
        "Split the request into smaller batches.",
    )
}

/// Usage error naming both the allowed limit and the received count (B1).
pub(super) fn over_limit_error(max: usize, got: usize) -> ControlError {
    ControlError::new(
        ControlErrorCode::Usage,
        format!("At most {max} items are allowed, got {got}."),
        "Split the request into smaller batches.",
    )
}

pub(super) type ResolveFuture<'a> = BoxFuture<'a, Result<ResolvedPath, ResolveError>>;
pub(super) type EntryDetailFuture<'a> = BoxFuture<
    'a,
    Result<mypikpak_domain::drive::DriveEntryDetail, mypikpak_domain::error::DomainError>,
>;
pub(super) type WorkIdsFuture<'a> = BoxFuture<'a, Result<Vec<String>, ControlError>>;

/// Validates a non-empty work list against `max` and runs `find` (B1).
pub(super) async fn validate_and_find_works(
    works: &[String],
    max: usize,
    find: WorkIdsFuture<'_>,
) -> Result<Vec<String>, ControlError> {
    if works.is_empty() {
        return Err(ControlError::new(
            ControlErrorCode::Usage,
            "At least one work is required.",
            "Pass one or more work paths, ids, or codes.",
        ));
    }
    if works.len() > max {
        return Err(over_limit_error(max, works.len()));
    }
    find.await
}

/// Outcome-unknown error carrying the optional mutation receipt (CLI-R12).
pub(super) fn outcome_unknown_error(
    hint: &'static str,
    receipt: Option<mypikpak_domain::drive::MutationReceiptId>,
) -> ControlError {
    let mut error = ControlError::new(
        ControlErrorCode::OutcomeUnknown,
        "The outcome of this command is unknown.",
        hint,
    );
    if let Some(receipt) = receipt {
        error.details.push(receipt.0);
    }
    error
}

/// Refuses an empty batch or one larger than `max` before any work starts (B1).
pub(super) fn check_batch_len(len: usize, max: usize) -> Option<ControlOutcome> {
    if len == 0 {
        return Some(ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)));
    }
    check_max_items(len, max)
}

/// Refuses a batch larger than `max` before any work starts (B1).
pub(super) fn check_max_items(len: usize, max: usize) -> Option<ControlOutcome> {
    if len > max {
        Some(ControlOutcome::Error(over_limit_error(max, len)))
    } else {
        None
    }
}

/// Answer when a command that requires confirmation arrives without it (CLI-R8).
pub(super) fn confirmation_required() -> ControlOutcome {
    ControlOutcome::Error(fixed_error(ControlErrorCode::ConfirmationRequired))
}

/// Returns `confirmation_required()` when a non-dry-run command arrives without `confirmed` (CLI-R8).
pub(super) fn require_confirmed(dry_run: bool, confirmed: bool) -> Option<ControlOutcome> {
    if !dry_run && !confirmed {
        Some(confirmation_required())
    } else {
        None
    }
}

/// Builds a failed `ItemRow` from the caller's item text and a `ControlError`.
pub(super) fn failed_item(item: impl Into<String>, error: &ControlError) -> ItemRow {
    ItemRow {
        item: item.into(),
        code: Some(error.code),
        message: Some(error.message.clone()),
    }
}

/// Maps a transfer/upload `stable_code` string (`core::transfers::state::stable_code`)
/// to its stable `ControlErrorCode` (CLI-R11, F13).
// reuse-ignore: CLI control handler/adapter for transfer_error_code; distinct from stable_code
pub(super) fn transfer_error_code(error_code: Option<&str>) -> ControlErrorCode {
    match error_code {
        Some("drive_space_full" | "space") => ControlErrorCode::DriveSpaceFull,
        Some(
            "traffic_quota_reached"
            | "daily_task_limit"
            | "upload_limit_exceeded"
            | "traffic"
            | "daily",
        ) => ControlErrorCode::QuotaReached,
        Some("network_failed" | "drive_timeout" | "rate_limited") => {
            ControlErrorCode::NetworkFailed
        }
        Some("drive_invalid_response" | "drive_pagination_limit") => {
            ControlErrorCode::ProviderFailed
        }
        Some(
            "drive_not_found"
            | "transfer_not_found"
            | "destination_unavailable"
            | "source_unreadable"
            | "transfer_source_expired"
            | "transfer_source_mismatch"
            | "source_changed",
        ) => ControlErrorCode::NotFound,
        Some("invalid_input" | "transfer_folder_limit" | "unsupported_capability") => {
            ControlErrorCode::Usage
        }
        Some("request_conflict") => ControlErrorCode::Busy,
        Some("outcome_unknown") => ControlErrorCode::OutcomeUnknown,
        Some("session_changed") => ControlErrorCode::NotLoggedIn,
        _ => ControlErrorCode::Failed,
    }
}

/// Emits listed rows in chunks and returns the `ControlData::Listed` outcome.
pub(super) async fn finish_listed(
    rows: Vec<ControlRow>,
    more: bool,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more,
        }),
        emitted,
    )
}

/// Emits written rows in chunks and returns the `ControlData::Written` outcome.
pub(super) async fn finish_written(
    rows: Vec<ControlRow>,
    dry_run: bool,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Written {
            rows: emitted,
            dry_run,
        }),
        emitted,
    )
}

#[cfg(test)]
pub(super) fn ok_unit_boxed() -> BoxFuture<'static, Result<(), mypikpak_domain::error::DomainError>>
{
    Box::pin(async { Ok(()) })
}

#[cfg(test)]
pub(super) fn test_file_entry(
    id: impl Into<String>,
    name: impl Into<String>,
    category: mypikpak_domain::drive::EntryCategory,
    size_bytes: Option<u64>,
) -> mypikpak_domain::drive::DriveEntry {
    mypikpak_domain::drive::DriveEntry {
        width: None,
        height: None,
        id: mypikpak_domain::drive::EntryId(id.into()),
        name: name.into(),
        kind: mypikpak_domain::drive::EntryKind::File,
        category,
        size_bytes,
        content_hash: None,
        modified_at: None,
        created_at: None,
        starred: false,
    }
}

#[cfg(test)]
pub(super) fn stub_resolve_entry(
    address: &str,
    name: &'static str,
    size_bytes: u64,
) -> BoxFuture<'static, Result<ResolvedPath, ResolveError>> {
    let id = address.strip_prefix("id:").unwrap_or(address).to_owned();
    Box::pin(async move {
        Ok(ResolvedPath::Entry(test_file_entry(
            id,
            name,
            mypikpak_domain::drive::EntryCategory::Video,
            Some(size_bytes),
        )))
    })
}

#[cfg(test)]
pub(super) fn assert_error_code(outcome: ControlOutcome, expected: ControlErrorCode) {
    match outcome {
        ControlOutcome::Error(error) => assert_eq!(error.code, expected),
        ControlOutcome::Data(_) => panic!("expected error {expected:?}"),
    }
}

#[cfg(test)]
pub(super) fn test_call() -> crate::wiring::control::areas::Call<'static> {
    crate::wiring::control::areas::Call {
        session_id: "sess-1",
        account_scope: "acct-1",
    }
}

#[cfg(test)]
pub(super) fn ok_vec_boxed<'a>(
    items: &'a [String],
) -> crate::wiring::control::read::BoxFuture<'a, Result<Vec<String>, ControlError>> {
    let ids = items.to_vec();
    Box::pin(async move { Ok(ids) })
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct CollectingSink {
    pub rows: Vec<ControlRow>,
    pub changed: Vec<ControlRow>,
}

#[cfg(test)]
impl CollectingSink {
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(test)]
pub(super) fn unconfirmed_write(id: &str) -> mypikpak_domain::control::ControlWrite {
    mypikpak_domain::control::ControlWrite {
        request_id: id.to_owned(),
        dry_run: false,
    }
}

#[cfg(test)]
pub(super) fn assert_confirmation_required(outcome: ControlOutcome, sink: &CollectingSink) {
    assert_error_code(outcome, ControlErrorCode::ConfirmationRequired);
    assert!(sink.rows.is_empty());
}

#[cfg(test)]
impl EventSink for CollectingSink {
    fn send_rows(
        &mut self,
        rows: Vec<ControlRow>,
    ) -> crate::wiring::control::read::BoxFuture<'_, bool> {
        self.rows.extend(rows);
        Box::pin(async { true })
    }

    fn send_changed(
        &mut self,
        row: ControlRow,
    ) -> crate::wiring::control::read::BoxFuture<'_, bool> {
        self.changed.push(row);
        Box::pin(async { true })
    }
}

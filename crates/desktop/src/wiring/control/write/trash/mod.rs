//! Trash commands (`rm`, `trashList`, `trashRestore`).
//! CLI-R7: moves to trash only; never permanently removes or clears the trash.
//! CLI-R8: `rm` requires explicit confirmation before any resolution or write.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use mypikpak_core::{
    drive::{
        DriveService,
        resolve::{ResolveError, ResolvedPath, WriteFolderCache},
    },
    search::SearchService,
    trash::{TRASH_BATCH_MAX, TrashListOutcome, TrashService},
};
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow,
        ControlWrite, EntryRow, ItemRow,
    },
    drive::{
        BatchItemResult, DriveEntry, DriveEntryDetail, EntryCategory, EntryId, MutationOutcome,
        MutationReceiptId,
    },
    error::DomainError,
    limits::{CONTROL_LIST_DEFAULT_ROWS, CONTROL_WRITE_MAX_ITEMS},
    trash::{RestoreOutcome, TrashEntry, TrashListQuery},
};

use super::super::{
    areas::Call,
    errors::{fixed_error, fixed_message, to_control_error},
    read::{
        BoxFuture, EventSink, detail_path, emit_rows_in_chunks, entry_to_row,
        resolve_error_to_control,
    },
};
use crate::wiring::AppState;

/// Narrow trash and drive service surface for CLI trash commands.
pub trait TrashContext: Send + Sync {
    // reuse-ignore: cached live CLI path resolve for rm (CLI-R9)
    fn resolve_for_write_cached<'a>(
        &'a self,
        session_id: &'a str,
        address: &'a str,
        cache: &'a mut WriteFolderCache,
    ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>>;

    // reuse-ignore: entry detail used to report old_path on rm
    fn get_entry<'a>(
        &'a self,
        session_id: &'a str,
        id: &'a EntryId,
    ) -> BoxFuture<'a, Result<DriveEntryDetail, DomainError>>;

    // reuse-ignore: TrashService::move_to_trash adapter (CLI-R7)
    fn move_to_trash<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        entry_ids: Vec<EntryId>,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>>;

    // reuse-ignore: TrashService::list_trash adapter for trashList
    fn list_trash<'a>(
        &'a self,
        session_id: &'a str,
        query: TrashListQuery,
    ) -> BoxFuture<'a, Result<TrashListOutcome, DomainError>>;

    // reuse-ignore: TrashService::restore_entries adapter for trashRestore
    fn restore_entries<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
    ) -> BoxFuture<'a, Result<RestoreOutcome, DomainError>>;

    // reuse-ignore: TrashService::pending_receipt adapter for CLI-R12 unknown outcomes
    fn pending_receipt(
        &self,
        session_id: &str,
        request_id: &str,
    ) -> Result<MutationReceiptId, DomainError>;
}

/// `AppState` adapter for trash commands.
pub struct AppTrash {
    drive: Arc<DriveService>,
    search: Arc<SearchService>,
    trash: Arc<TrashService>,
}

impl AppTrash {
    pub fn from_state(state: &AppState) -> Self {
        Self {
            drive: Arc::clone(&state.drive),
            search: Arc::clone(&state.search),
            trash: Arc::clone(&state.trash),
        }
    }
}

impl TrashContext for AppTrash {
    // reuse-ignore: CLI control handler/adapter for resolve_for_write_cached; distinct from resolve_for_write_cached
    fn resolve_for_write_cached<'a>(
        &'a self,
        session_id: &'a str,
        address: &'a str,
        cache: &'a mut WriteFolderCache,
    ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
        super::common::resolve_for_write_cached(
            &self.drive,
            &self.search,
            session_id,
            address,
            cache,
        )
    }

    fn get_entry<'a>(
        &'a self,
        session_id: &'a str,
        id: &'a EntryId,
    ) -> super::common::EntryDetailFuture<'a> {
        Box::pin(async move { self.drive.get_entry(session_id, id).await })
    }

    fn move_to_trash<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        entry_ids: Vec<EntryId>,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>> {
        Box::pin(async move {
            self.trash
                .move_to_trash(session_id, request_id, entry_ids)
                .await
        })
    }

    fn list_trash<'a>(
        &'a self,
        session_id: &'a str,
        query: TrashListQuery,
    ) -> BoxFuture<'a, Result<TrashListOutcome, DomainError>> {
        Box::pin(async move { self.trash.list_trash(session_id, query).await })
    }

    fn restore_entries<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
    ) -> BoxFuture<'a, Result<RestoreOutcome, DomainError>> {
        Box::pin(async move {
            self.trash
                .restore_entries(session_id, request_id, entry_ids, target)
                .await
        })
    }

    fn pending_receipt(
        &self,
        session_id: &str,
        request_id: &str,
    ) -> Result<MutationReceiptId, DomainError> {
        self.trash.pending_receipt(session_id, request_id)
    }
}

/// Dispatches one trash request.
// reuse-ignore: control trash area entry point per headless-cli.md contract
pub async fn run(
    ctx: &dyn TrashContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    match request {
        ControlRequest::Rm {
            write,
            items,
            confirmed,
        } => run_rm(ctx, call.session_id, write, items, *confirmed, sink).await,
        ControlRequest::TrashList { limit } => {
            run_trash_list(ctx, call.session_id, *limit, sink).await
        }
        ControlRequest::TrashRestore { write, ids } => {
            run_trash_restore(ctx, call.session_id, write, ids, sink).await
        }
        _ => (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        ),
    }
}

// reuse-ignore: CLI control handler/adapter for run_rm; distinct from run_star
async fn run_rm(
    ctx: &dyn TrashContext,
    session_id: &str,
    write: &ControlWrite,
    items: &[String],
    confirmed: bool,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    // CLI-R8: check confirmation before resolving anything; dry run needs no yes.
    if let Some(outcome) = super::common::require_confirmed(write.dry_run, confirmed) {
        return (outcome, 0);
    }
    if items.len() > CONTROL_WRITE_MAX_ITEMS {
        return (ControlOutcome::Error(item_limit_error(items.len())), 0);
    }
    if items.is_empty() {
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: 0,
                dry_run: write.dry_run,
            }),
            0,
        );
    }

    let mut cache = WriteFolderCache::default();
    let mut seen = HashSet::new();
    let mut resolved: Vec<(String, DriveEntry, Option<String>)> = Vec::new();
    for address in items {
        let entry = match ctx
            .resolve_for_write_cached(session_id, address, &mut cache)
            .await
        {
            Ok(ResolvedPath::Root) => {
                return (
                    ControlOutcome::Error(ControlError::new(
                        ControlErrorCode::Usage,
                        "The root folder cannot be moved to the trash.",
                        "Specify an item inside the root folder.",
                    )),
                    0,
                );
            }
            Ok(ResolvedPath::Entry(entry)) => entry,
            Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
        };
        if !seen.insert(entry.id.clone()) {
            continue;
        }
        let old_path = match ctx.get_entry(session_id, &entry.id).await {
            Ok(detail) => Some(detail_path(&detail)),
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        resolved.push((address.clone(), entry, old_path));
    }

    if write.dry_run {
        let rows: Vec<ControlRow> = resolved
            .into_iter()
            .map(|(_, entry, old_path)| {
                let mut row = entry_to_row(&entry, None);
                row.old_path = old_path;
                ControlRow::Entry(row)
            })
            .collect();
        return super::common::finish_written(rows, true, sink).await;
    }

    let mut rows = Vec::with_capacity(resolved.len());
    let mut had_failure = false;

    for (chunk_idx, chunk) in resolved.chunks(TRASH_BATCH_MAX).enumerate() {
        let req_id = chunk_request_id(&write.request_id, chunk_idx);
        let chunk_ids: Vec<EntryId> = chunk.iter().map(|(_, entry, _)| entry.id.clone()).collect();
        let results = match ctx.move_to_trash(session_id, &req_id, chunk_ids).await {
            Ok(results) => results,
            Err(DomainError::MutationUnknown) => {
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (
                    ControlOutcome::Error(unknown_outcome_error(ctx, session_id, &req_id, None)),
                    0,
                );
            }
            Err(error) => {
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (ControlOutcome::Error(to_control_error(error)), 0);
            }
        };

        let by_id: HashMap<&EntryId, &(String, DriveEntry, Option<String>)> =
            chunk.iter().map(|item| (&item.1.id, item)).collect();

        for item in results {
            if item.outcome == MutationOutcome::Unknown {
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (
                    ControlOutcome::Error(unknown_outcome_error(
                        ctx,
                        session_id,
                        &req_id,
                        item.receipt.as_ref(),
                    )),
                    0,
                );
            }
            let Some((address, entry, old_path)) = by_id.get(&item.entry_id) else {
                continue;
            };
            match item.outcome {
                MutationOutcome::Succeeded => {
                    let mut row = entry_to_row(entry, None);
                    row.old_path = old_path.clone();
                    rows.push(ControlRow::Entry(row));
                }
                MutationOutcome::Failed => {
                    had_failure = true;
                    rows.push(ControlRow::Item(ItemRow {
                        item: address.clone(),
                        code: Some(ControlErrorCode::Failed),
                        message: item.code,
                    }));
                }
                MutationOutcome::Unknown => {}
            }
        }
    }

    let emitted = emit_rows_in_chunks(rows, sink).await;
    if had_failure {
        (
            ControlOutcome::Error(fixed_error(ControlErrorCode::PartFailed)),
            emitted,
        )
    } else {
        (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: false,
            }),
            emitted,
        )
    }
}

// reuse-ignore: CLI control handler/adapter for run_trash_list; distinct from run
async fn run_trash_list(
    ctx: &dyn TrashContext,
    session_id: &str,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let cap = limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let mut items: Vec<TrashEntry> = Vec::new();
    let mut cursor = None;
    loop {
        let query = TrashListQuery {
            cursor,
            ..Default::default()
        };
        let outcome = match ctx.list_trash(session_id, query).await {
            Ok(outcome) => outcome,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        items.extend(outcome.page.items);
        if items.len() > cap {
            break;
        }
        cursor = outcome.page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }

    let more = items.len() > cap;
    items.truncate(cap);

    let rows: Vec<ControlRow> = items
        .into_iter()
        .map(|entry| ControlRow::Entry(trash_entry_row(&entry)))
        .collect();
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more,
        }),
        emitted,
    )
}

// reuse-ignore: CLI control handler/adapter for run_trash_restore; distinct from run_star
async fn run_trash_restore(
    ctx: &dyn TrashContext,
    session_id: &str,
    write: &ControlWrite,
    ids: &[String],
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    if ids.len() > CONTROL_WRITE_MAX_ITEMS {
        return (ControlOutcome::Error(item_limit_error(ids.len())), 0);
    }
    if ids.is_empty() {
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: 0,
                dry_run: write.dry_run,
            }),
            0,
        );
    }

    let mut seen = HashSet::new();
    let mut unique_ids = Vec::with_capacity(ids.len());
    for raw in ids {
        let normalized = raw.strip_prefix("id:").unwrap_or(raw).to_owned();
        if normalized.is_empty() || normalized.chars().any(char::is_control) {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Usage,
                    "Invalid trash entry id.",
                    "Provide entry ids from `mypikpak trash list`.",
                )),
                0,
            );
        }
        let id = EntryId(normalized);
        if seen.insert(id.clone()) {
            unique_ids.push(id);
        }
    }

    if write.dry_run {
        let rows: Vec<ControlRow> = unique_ids
            .into_iter()
            .map(|id| {
                ControlRow::Entry(EntryRow {
                    id: Some(id.0),
                    name: String::new(),
                    category: EntryCategory::Other,
                    path: None,
                    size_bytes: None,
                    modified_at: None,
                    purge_at: None,
                    old_path: None,
                    starred: None,
                })
            })
            .collect();
        return super::common::finish_written(rows, true, sink).await;
    }

    let mut rows = Vec::with_capacity(unique_ids.len());
    let mut had_failure = false;

    for (chunk_idx, chunk) in unique_ids.chunks(TRASH_BATCH_MAX).enumerate() {
        let req_id = chunk_request_id(&write.request_id, chunk_idx);
        let outcome = match ctx
            .restore_entries(session_id, &req_id, chunk.to_vec(), None)
            .await
        {
            Ok(outcome) => outcome,
            Err(DomainError::MutationUnknown) => {
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (
                    ControlOutcome::Error(unknown_outcome_error(ctx, session_id, &req_id, None)),
                    0,
                );
            }
            Err(error) => {
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (ControlOutcome::Error(to_control_error(error)), 0);
            }
        };

        match outcome {
            RestoreOutcome::Restored(results) => {
                let mut answered = HashSet::new();
                for item in results {
                    answered.insert(item.entry_id.clone());
                    if item.outcome == MutationOutcome::Unknown {
                        let _ = emit_rows_in_chunks(rows, sink).await;
                        return (
                            ControlOutcome::Error(unknown_outcome_error(
                                ctx,
                                session_id,
                                &req_id,
                                item.receipt.as_ref(),
                            )),
                            0,
                        );
                    }
                    match item.outcome {
                        MutationOutcome::Succeeded => {
                            let name = item.final_name.unwrap_or(item.name);
                            rows.push(ControlRow::Entry(EntryRow {
                                id: Some(item.entry_id.0),
                                name,
                                category: EntryCategory::Other,
                                path: None,
                                size_bytes: None,
                                modified_at: None,
                                purge_at: None,
                                old_path: None,
                                starred: None,
                            }));
                        }
                        MutationOutcome::Failed => {
                            had_failure = true;
                            let code = if item.code.as_deref() == Some("not_found")
                                || item.code.as_deref() == Some("trash_not_found")
                            {
                                ControlErrorCode::NotFound
                            } else {
                                ControlErrorCode::Failed
                            };
                            rows.push(ControlRow::Item(ItemRow {
                                item: item.entry_id.0,
                                code: Some(code),
                                message: item
                                    .code
                                    .or_else(|| Some(fixed_message(code).0.to_owned())),
                            }));
                        }
                        MutationOutcome::Unknown => {}
                    }
                }
                for id in chunk {
                    if !answered.contains(id) {
                        had_failure = true;
                        rows.push(ControlRow::Item(ItemRow {
                            item: id.0.clone(),
                            code: Some(ControlErrorCode::NotFound),
                            message: Some(fixed_message(ControlErrorCode::NotFound).0.to_owned()),
                        }));
                    }
                }
            }
            RestoreOutcome::OriginalParentMissing {
                missing_ids,
                original_path_label,
            } => {
                had_failure = true;
                let missing_set: HashSet<EntryId> = missing_ids.iter().cloned().collect();
                for id in missing_ids {
                    rows.push(ControlRow::Item(ItemRow {
                        item: id.0,
                        code: Some(ControlErrorCode::NotFound),
                        message: Some(format!(
                            "Original parent folder is missing ({original_path_label})."
                        )),
                    }));
                }
                for id in chunk {
                    if !missing_set.contains(id) {
                        rows.push(ControlRow::Item(ItemRow {
                            item: id.0.clone(),
                            code: Some(ControlErrorCode::Failed),
                            message: Some("Not restored.".to_owned()),
                        }));
                    }
                }
            }
        }
    }

    let emitted = emit_rows_in_chunks(rows, sink).await;
    if had_failure {
        (
            ControlOutcome::Error(fixed_error(ControlErrorCode::PartFailed)),
            emitted,
        )
    } else {
        (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: false,
            }),
            emitted,
        )
    }
}

fn trash_entry_row(entry: &TrashEntry) -> EntryRow {
    EntryRow {
        id: Some(entry.id.0.clone()),
        name: entry.name.clone(),
        category: entry.category,
        path: (!entry.original_path_label.is_empty())
            .then(|| crate::wiring::control::paths::label_to_path(&entry.original_path_label)),
        size_bytes: entry.size_bytes,
        modified_at: None,
        purge_at: entry.purge_at.clone(),
        old_path: None,
        starred: None,
    }
}

fn chunk_request_id(base: &str, chunk_index: usize) -> String {
    if chunk_index == 0 {
        base.to_owned()
    } else {
        format!("{base}:{chunk_index}")
    }
}

fn item_limit_error(count: usize) -> ControlError {
    ControlError::new(
        ControlErrorCode::Usage,
        format!("Too many items: {count} (at most {CONTROL_WRITE_MAX_ITEMS})."),
        "Split the command into smaller batches.",
    )
}

// reuse-ignore: fetches optional TrashContext receipt before delegating to common::outcome_unknown_error
fn unknown_outcome_error(
    ctx: &dyn TrashContext,
    session_id: &str,
    request_id: &str,
    known_receipt: Option<&MutationReceiptId>,
) -> ControlError {
    let receipt = known_receipt
        .cloned()
        .or_else(|| ctx.pending_receipt(session_id, request_id).ok());
    super::common::outcome_unknown_error("Check the trash before trying again.", receipt)
}

#[cfg(test)]
mod tests;

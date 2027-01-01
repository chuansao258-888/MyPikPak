//! Writing commands for the drive (`mkdir`, `mv`, `cp`, `rename`, `renameMany`).
//! All paths are resolved live before the first write (CLI-R9), dry runs call
//! no writing service (CLI-R8), and unknown outcomes report their receipt
//! without retrying (CLI-R12).

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use mypikpak_core::{
    drive::{
        DriveService, MoveHints, WRITE_BATCH_MAX,
        resolve::{PathResolver, ResolveError, ResolvedPath, WriteFolderCache, parse_drive_path},
    },
    search::SearchService,
};
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow,
        ControlWrite, EntryRow, ItemRow, RenamePair,
    },
    drive::{
        BatchItemResult, DriveEntry, DriveEntryDetail, DriveEntryHead, EntryCategory, EntryId,
        EntryKind, FolderCreateOutcome, MutationOutcome, MutationReceiptId, RenameOutcome,
    },
    error::DomainError,
    limits::CONTROL_WRITE_MAX_ITEMS,
};

use super::super::{
    areas::Call,
    errors::{fixed_error, fixed_message, map_domain_error, to_control_error},
    paths::{detail_parent_id, detail_parent_path, detail_path, join_child_path},
    read::{BoxFuture, EventSink, emit_rows_in_chunks, resolve_error_to_control},
};
use crate::wiring::AppState;

/// Narrow drive service surface for CLI write commands.
pub trait DriveContext: Send + Sync {
    // reuse-ignore: cached live CLI path resolve for writing commands
    fn resolve_for_write_cached<'a>(
        &'a self,
        session_id: &'a str,
        address: &'a str,
        cache: &'a mut WriteFolderCache,
    ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>>;

    // reuse-ignore: strict live folder listing for write conflict checks (CLI-R9)
    fn list_folder_strict<'a>(
        &'a self,
        session_id: &'a str,
        folder: Option<&'a EntryId>,
    ) -> BoxFuture<'a, Result<Vec<DriveEntry>, DomainError>>;

    // reuse-ignore: entry detail used to compute old_path and subtree checks
    fn get_entry<'a>(
        &'a self,
        session_id: &'a str,
        id: &'a EntryId,
    ) -> BoxFuture<'a, Result<DriveEntryDetail, DomainError>>;

    // reuse-ignore: DriveService::create_folder adapter so open pages follow (CLI-R13)
    fn create_folder<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        parent_id: Option<EntryId>,
        name: String,
    ) -> BoxFuture<'a, Result<FolderCreateOutcome, DomainError>>;

    // reuse-ignore: DriveService::rename_entry adapter so open pages follow (CLI-R13)
    fn rename_entry<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        entry_id: EntryId,
        new_name: String,
    ) -> BoxFuture<'a, Result<RenameOutcome, DomainError>>;

    // reuse-ignore: DriveService::move_entries_with_hints adapter so open pages follow (CLI-R13)
    fn move_entries_with_hints<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
        hints: MoveHints,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>>;

    // reuse-ignore: DriveService::copy_entries adapter so open pages follow (CLI-R13)
    fn copy_entries<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>>;

    // reuse-ignore: DriveService::pending_receipt adapter for CLI-R12 unknown outcomes
    fn pending_receipt<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
    ) -> BoxFuture<'a, Result<MutationReceiptId, DomainError>>;
}

/// `AppState` adapter for drive write commands.
pub struct AppDrive {
    drive: Arc<DriveService>,
    search: Arc<SearchService>,
}

impl AppDrive {
    pub fn from_state(state: &AppState) -> Self {
        Self {
            drive: Arc::clone(&state.drive),
            search: Arc::clone(&state.search),
        }
    }
}

impl DriveContext for AppDrive {
    // reuse-ignore: CLI control handler/adapter for resolve_for_write_cached; distinct from resolve_for_write_cached
    fn resolve_for_write_cached<'a>(
        &'a self,
        session_id: &'a str,
        address: &'a str,
        cache: &'a mut WriteFolderCache,
    ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
        Box::pin(async move {
            PathResolver {
                drive: self.drive.as_ref(),
                search: self.search.as_ref(),
            }
            .for_write_cached(session_id, address, cache)
            .await
        })
    }

    fn list_folder_strict<'a>(
        &'a self,
        session_id: &'a str,
        folder: Option<&'a EntryId>,
    ) -> BoxFuture<'a, Result<Vec<DriveEntry>, DomainError>> {
        Box::pin(async move { self.drive.list_folder_strict(session_id, folder).await })
    }

    fn get_entry<'a>(
        &'a self,
        session_id: &'a str,
        id: &'a EntryId,
    ) -> BoxFuture<'a, Result<DriveEntryDetail, DomainError>> {
        Box::pin(async move { self.drive.get_entry(session_id, id).await })
    }

    fn create_folder<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        parent_id: Option<EntryId>,
        name: String,
    ) -> BoxFuture<'a, Result<FolderCreateOutcome, DomainError>> {
        Box::pin(async move {
            self.drive
                .create_folder(session_id, request_id, parent_id, name)
                .await
        })
    }

    fn rename_entry<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        entry_id: EntryId,
        new_name: String,
    ) -> BoxFuture<'a, Result<RenameOutcome, DomainError>> {
        Box::pin(async move {
            self.drive
                .rename_entry(session_id, request_id, entry_id, new_name)
                .await
        })
    }

    fn move_entries_with_hints<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
        hints: MoveHints,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>> {
        Box::pin(async move {
            self.drive
                .move_entries_with_hints(session_id, request_id, entry_ids, target, hints)
                .await
        })
    }

    fn copy_entries<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>> {
        Box::pin(async move {
            self.drive
                .copy_entries(session_id, request_id, entry_ids, target)
                .await
        })
    }

    fn pending_receipt<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
    ) -> BoxFuture<'a, Result<MutationReceiptId, DomainError>> {
        Box::pin(async move { self.drive.pending_receipt(session_id, request_id).await })
    }
}

/// Dispatches one drive write request.
// reuse-ignore: control write area entry point per headless-cli.md contract
pub async fn run(
    ctx: &dyn DriveContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    match request {
        ControlRequest::Mkdir {
            write,
            path,
            parents,
        } => run_mkdir(ctx, call.session_id, write, path, *parents, sink).await,
        ControlRequest::Mv {
            write,
            items,
            folder,
        } => run_move_or_copy(ctx, call.session_id, write, items, folder, true, sink).await,
        ControlRequest::Cp {
            write,
            items,
            folder,
        } => run_move_or_copy(ctx, call.session_id, write, items, folder, false, sink).await,
        ControlRequest::Rename { write, item, name } => {
            run_rename(ctx, call.session_id, write, item, name, sink).await
        }
        ControlRequest::RenameMany { write, pairs } => {
            run_rename_many(ctx, call.session_id, write, pairs, sink).await
        }
        _ => (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        ),
    }
}

// reuse-ignore: CLI control handler/adapter for run_mkdir; distinct from run_star
async fn run_mkdir(
    ctx: &dyn DriveContext,
    session_id: &str,
    write: &ControlWrite,
    path: &str,
    parents: bool,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    if path.chars().any(char::is_control) {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
            0,
        );
    }
    let Some(raw_segments) = parse_drive_path(path) else {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
            0,
        );
    };
    let segments: Vec<String> = raw_segments.into_iter().map(str::to_owned).collect();

    let mut to_create: Vec<(Option<EntryId>, String, String)> = Vec::new();
    let mut parent_id: Option<EntryId> = None;
    let mut current_path = String::from("/");

    if parents {
        let mut missing = false;
        for segment in segments {
            let next_path = join_child_path(&current_path, &segment);
            if missing {
                to_create.push((None, segment, next_path.clone()));
                current_path = next_path;
                continue;
            }
            let listed = match ctx.list_folder_strict(session_id, parent_id.as_ref()).await {
                Ok(entries) => entries,
                Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
            };
            let matches: Vec<DriveEntry> = listed
                .into_iter()
                .filter(|entry| entry.name == segment)
                .collect();
            match matches.len() {
                0 => {
                    missing = true;
                    to_create.push((parent_id.clone(), segment, next_path.clone()));
                }
                1 => {
                    let entry = &matches[0];
                    if entry.kind != EntryKind::Folder {
                        return (
                            ControlOutcome::Error(fixed_error(ControlErrorCode::NameConflict)),
                            0,
                        );
                    }
                    parent_id = Some(entry.id.clone());
                }
                _ => {
                    let ids: Vec<String> = matches.iter().map(|entry| entry.id.0.clone()).collect();
                    let mut error = ControlError::new(
                        ControlErrorCode::AmbiguousPath,
                        format!(
                            "More than one item has this name (ids: {}).",
                            ids.join(", ")
                        ),
                        "Specify the parent by id:<id>.",
                    );
                    error.details = ids;
                    return (ControlOutcome::Error(error), 0);
                }
            }
            current_path = next_path;
        }
    } else {
        let (leaf, parent_segments) = match segments.split_last() {
            Some(parts) => parts,
            None => {
                return (
                    ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
                    0,
                );
            }
        };
        let parent_addr = if parent_segments.is_empty() {
            String::from("/")
        } else {
            format!("/{}", parent_segments.join("/"))
        };
        let mut cache = WriteFolderCache::default();
        let resolved_parent = match ctx
            .resolve_for_write_cached(session_id, &parent_addr, &mut cache)
            .await
        {
            Ok(ResolvedPath::Root) => None,
            Ok(ResolvedPath::Entry(entry)) if entry.kind == EntryKind::Folder => Some(entry.id),
            Ok(ResolvedPath::Entry(_)) => {
                return (
                    ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
                    0,
                );
            }
            Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
        };
        let listed = match ctx
            .list_folder_strict(session_id, resolved_parent.as_ref())
            .await
        {
            Ok(entries) => entries,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        if listed.iter().any(|entry| entry.name == *leaf) {
            return (
                ControlOutcome::Error(fixed_error(ControlErrorCode::NameConflict)),
                0,
            );
        }
        to_create.push((
            resolved_parent,
            leaf.clone(),
            join_child_path(&parent_addr, leaf),
        ));
    }

    if to_create.is_empty() {
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: 0,
                dry_run: write.dry_run,
            }),
            0,
        );
    }

    if write.dry_run {
        let rows: Vec<ControlRow> = to_create
            .into_iter()
            .map(|(_, name, full_path)| {
                ControlRow::Entry(EntryRow {
                    id: None,
                    name,
                    category: EntryCategory::Folder,
                    path: Some(full_path),
                    size_bytes: None,
                    modified_at: None,
                    purge_at: None,
                    old_path: None,
                    starred: None,
                })
            })
            .collect();
        let emitted = emit_rows_in_chunks(rows, sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }

    let mut rows = Vec::with_capacity(to_create.len());
    let mut created_parent: Option<EntryId> = None;
    for (idx, (explicit_parent, name, full_path)) in to_create.into_iter().enumerate() {
        let target_parent = if idx == 0 {
            explicit_parent
        } else {
            created_parent.clone()
        };
        let req_id = chunk_request_id(&write.request_id, idx);
        match ctx
            .create_folder(session_id, &req_id, target_parent, name)
            .await
        {
            Ok(FolderCreateOutcome::Created(entry)) => {
                created_parent = Some(entry.id.clone());
                rows.push(ControlRow::Entry(entry_row(&entry, Some(full_path), None)));
            }
            Ok(FolderCreateOutcome::NameConflict { .. }) => {
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (
                    ControlOutcome::Error(fixed_error(ControlErrorCode::NameConflict)),
                    0,
                );
            }
            Err(DomainError::MutationUnknown) => {
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (
                    ControlOutcome::Error(
                        unknown_outcome_error(ctx, session_id, &req_id, None).await,
                    ),
                    0,
                );
            }
            Err(error) => {
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (ControlOutcome::Error(to_control_error(error)), 0);
            }
        }
    }

    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Written {
            rows: emitted,
            dry_run: false,
        }),
        emitted,
    )
}

// reuse-ignore: CLI control handler/adapter for run_move_or_copy; distinct from run_star
async fn run_move_or_copy(
    ctx: &dyn DriveContext,
    session_id: &str,
    write: &ControlWrite,
    items: &[String],
    folder: &str,
    is_move: bool,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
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
    let (target_id, target_path, target_detail) = match ctx
        .resolve_for_write_cached(session_id, folder, &mut cache)
        .await
    {
        Ok(ResolvedPath::Root) => (None, String::from("/"), None),
        Ok(ResolvedPath::Entry(entry)) if entry.kind == EntryKind::Folder => {
            let detail = match ctx.get_entry(session_id, &entry.id).await {
                Ok(detail) => detail,
                Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
            };
            let path = detail_path(&detail);
            (Some(entry.id), path, Some(detail))
        }
        Ok(ResolvedPath::Entry(_)) => {
            return (
                ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
                0,
            );
        }
        Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
    };

    // Resolve all items before any write (CLI-R9).
    let mut seen = HashSet::new();
    let mut resolved: Vec<(String, DriveEntry, DriveEntryDetail)> = Vec::new();
    for address in items {
        let entry = match ctx
            .resolve_for_write_cached(session_id, address, &mut cache)
            .await
        {
            Ok(ResolvedPath::Root) => {
                return (
                    ControlOutcome::Error(ControlError::new(
                        ControlErrorCode::Usage,
                        "The root folder cannot be moved or copied.",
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
        if entry.kind == EntryKind::Folder
            && is_same_or_descendant(&entry.id, target_detail.as_ref())
        {
            let verb = if is_move { "moved" } else { "copied" };
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Usage,
                    format!("A folder cannot be {verb} into itself or below itself."),
                    "Choose a different destination folder.",
                )),
                0,
            );
        }
        let detail = match ctx.get_entry(session_id, &entry.id).await {
            Ok(detail) => detail,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        resolved.push((address.clone(), entry, detail));
    }

    if write.dry_run {
        let rows: Vec<ControlRow> = resolved
            .into_iter()
            .map(|(_, entry, detail)| {
                let old_path = is_move.then(|| detail_path(&detail));
                let new_path = join_child_path(&target_path, &entry.name);
                let mut row = entry_row(&entry, Some(new_path), old_path);
                if !is_move {
                    row.id = None;
                }
                ControlRow::Entry(row)
            })
            .collect();
        let emitted = emit_rows_in_chunks(rows, sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }

    let mut rows = Vec::with_capacity(resolved.len());
    let mut had_failure = false;
    let target_head = target_detail.as_ref().map(detail_head);

    for (chunk_idx, chunk) in resolved.chunks(WRITE_BATCH_MAX).enumerate() {
        let req_id = chunk_request_id(&write.request_id, chunk_idx);
        let chunk_ids: Vec<EntryId> = chunk.iter().map(|(_, entry, _)| entry.id.clone()).collect();
        let source_ids: HashSet<EntryId> = chunk_ids.iter().cloned().collect();
        let before_ids: HashSet<EntryId> = if is_move {
            HashSet::new()
        } else {
            ctx.list_folder_strict(session_id, target_id.as_ref())
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|entry| entry.id)
                .collect()
        };
        let results = if is_move {
            let hints = MoveHints {
                captures: chunk
                    .iter()
                    .map(|(_, _, detail)| detail_head(detail))
                    .collect(),
                user_write_version: None,
                target_head: target_head.clone(),
            };
            ctx.move_entries_with_hints(session_id, &req_id, chunk_ids, target_id.clone(), hints)
                .await
        } else {
            ctx.copy_entries(session_id, &req_id, chunk_ids, target_id.clone())
                .await
        };

        let results = match results {
            Ok(results) => results,
            Err(DomainError::MutationUnknown) => {
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (
                    ControlOutcome::Error(
                        unknown_outcome_error(ctx, session_id, &req_id, None).await,
                    ),
                    0,
                );
            }
            Err(error) => {
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (ControlOutcome::Error(to_control_error(error)), 0);
            }
        };

        let after_by_name: HashMap<String, DriveEntry> = if is_move {
            HashMap::new()
        } else {
            ctx.list_folder_strict(session_id, target_id.as_ref())
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|entry| !source_ids.contains(&entry.id) && !before_ids.contains(&entry.id))
                .map(|entry| (entry.name.clone(), entry))
                .collect()
        };

        let by_id: HashMap<&EntryId, &(String, DriveEntry, DriveEntryDetail)> =
            chunk.iter().map(|item| (&item.1.id, item)).collect();

        for item in results {
            if item.outcome == MutationOutcome::Unknown {
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (
                    ControlOutcome::Error(
                        unknown_outcome_error(ctx, session_id, &req_id, item.receipt.as_ref())
                            .await,
                    ),
                    0,
                );
            }
            let Some((address, entry, detail)) = by_id.get(&item.entry_id) else {
                continue;
            };
            match item.outcome {
                MutationOutcome::Succeeded => {
                    let final_name = item.final_name.unwrap_or_else(|| entry.name.clone());
                    let new_path = join_child_path(&target_path, &final_name);
                    let old_path = is_move.then(|| detail_path(detail));
                    let mut updated = entry.clone();
                    updated.name = final_name.clone();
                    let mut row = entry_row(&updated, Some(new_path), old_path);
                    if !is_move {
                        if let Some(copied) = after_by_name.get(&final_name) {
                            row.id = Some(copied.id.0.clone());
                            row.modified_at = copied.modified_at.clone();
                        } else {
                            row.id = None;
                        }
                    }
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

// reuse-ignore: CLI control handler/adapter for run_rename; distinct from run_star
async fn run_rename(
    ctx: &dyn DriveContext,
    session_id: &str,
    write: &ControlWrite,
    item: &str,
    name: &str,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let mut cache = WriteFolderCache::default();
    let entry = match ctx
        .resolve_for_write_cached(session_id, item, &mut cache)
        .await
    {
        Ok(ResolvedPath::Root) => {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Usage,
                    "The root folder cannot be renamed.",
                    "Specify an item inside the root folder.",
                )),
                0,
            );
        }
        Ok(ResolvedPath::Entry(entry)) => entry,
        Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
    };
    let detail = match ctx.get_entry(session_id, &entry.id).await {
        Ok(detail) => detail,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let old_path = detail_path(&detail);
    let parent_path = detail_parent_path(&detail);
    let new_path = join_child_path(&parent_path, name);

    if write.dry_run {
        let mut preview = entry;
        preview.name = name.to_owned();
        let rows = vec![ControlRow::Entry(entry_row(
            &preview,
            Some(new_path),
            Some(old_path),
        ))];
        let emitted = emit_rows_in_chunks(rows, sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }

    match ctx
        .rename_entry(session_id, &write.request_id, entry.id, name.to_owned())
        .await
    {
        Ok(RenameOutcome::Renamed(updated)) => {
            let final_path = join_child_path(&parent_path, &updated.name);
            let rows = vec![ControlRow::Entry(entry_row(
                &updated,
                Some(final_path),
                Some(old_path),
            ))];
            let emitted = emit_rows_in_chunks(rows, sink).await;
            (
                ControlOutcome::Data(ControlData::Written {
                    rows: emitted,
                    dry_run: false,
                }),
                emitted,
            )
        }
        Ok(RenameOutcome::NameConflict { .. }) => (
            ControlOutcome::Error(fixed_error(ControlErrorCode::NameConflict)),
            0,
        ),
        Err(DomainError::MutationUnknown) => (
            ControlOutcome::Error(
                unknown_outcome_error(ctx, session_id, &write.request_id, None).await,
            ),
            0,
        ),
        Err(error) => (ControlOutcome::Error(to_control_error(error)), 0),
    }
}

// reuse-ignore: CLI control handler/adapter for run_rename_many; distinct from run_star
async fn run_rename_many(
    ctx: &dyn DriveContext,
    session_id: &str,
    write: &ControlWrite,
    pairs: &[RenamePair],
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    if pairs.len() > CONTROL_WRITE_MAX_ITEMS {
        return (ControlOutcome::Error(item_limit_error(pairs.len())), 0);
    }
    if pairs.is_empty() {
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: 0,
                dry_run: write.dry_run,
            }),
            0,
        );
    }

    // Validate all target names before any remote resolution or write (CLI-R17).
    for pair in pairs {
        if let Err(error) = validate_new_name(&pair.name) {
            return (ControlOutcome::Error(error), 0);
        }
    }

    // Resolve all items and record their current parents before the first write.
    let mut cache = WriteFolderCache::default();
    let mut seen_ids = HashSet::new();
    struct PlannedRename {
        address: String,
        entry: DriveEntry,
        parent_id: Option<EntryId>,
        parent_path: String,
        old_path: String,
        new_name: String,
    }
    let mut planned = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let entry = match ctx
            .resolve_for_write_cached(session_id, &pair.item, &mut cache)
            .await
        {
            Ok(ResolvedPath::Root) => {
                return (
                    ControlOutcome::Error(ControlError::new(
                        ControlErrorCode::Usage,
                        "The root folder cannot be renamed.",
                        "Specify an item inside the root folder.",
                    )),
                    0,
                );
            }
            Ok(ResolvedPath::Entry(entry)) => entry,
            Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
        };
        if !seen_ids.insert(entry.id.clone()) {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Usage,
                    "The same item appears more than once in rename list.",
                    "Keep one rename pair per item.",
                )),
                0,
            );
        }
        let detail = match ctx.get_entry(session_id, &entry.id).await {
            Ok(detail) => detail,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        let parent_id = detail_parent_id(&detail);
        let parent_path = detail_parent_path(&detail);
        let old_path = detail_path(&detail);
        planned.push(PlannedRename {
            address: pair.item.clone(),
            entry,
            parent_id,
            parent_path,
            old_path,
            new_name: pair.name.clone(),
        });
    }

    // Refuse duplicate target names in the same folder.
    let mut target_names: HashSet<(Option<String>, String)> = HashSet::new();
    let mut renamed_away: HashSet<(Option<String>, String)> = HashSet::new();
    let mut parents_to_list: Vec<Option<EntryId>> = Vec::new();
    let mut listed_keys: HashSet<Option<String>> = HashSet::new();
    for item in &planned {
        let parent_key = item.parent_id.as_ref().map(|id| id.0.clone());
        if !target_names.insert((parent_key.clone(), item.new_name.clone())) {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::NameConflict,
                    "Two items would receive the same name in the same folder.",
                    "Choose distinct names for each item.",
                )),
                0,
            );
        }
        if item.entry.name != item.new_name {
            renamed_away.insert((parent_key.clone(), item.entry.name.clone()));
        }
        if listed_keys.insert(parent_key) {
            parents_to_list.push(item.parent_id.clone());
        }
    }

    // Check against live contents of each touched folder so a name taken by an
    // item not being renamed away stops the whole command before any write.
    let mut folder_entries: HashMap<Option<String>, Vec<DriveEntry>> = HashMap::new();
    for parent_id in parents_to_list {
        let key = parent_id.as_ref().map(|id| id.0.clone());
        let listed = match ctx.list_folder_strict(session_id, parent_id.as_ref()).await {
            Ok(entries) => entries,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        folder_entries.insert(key, listed);
    }

    let renaming_ids: HashSet<EntryId> = planned.iter().map(|item| item.entry.id.clone()).collect();
    for item in &planned {
        let parent_key = item.parent_id.as_ref().map(|id| id.0.clone());
        let Some(entries) = folder_entries.get(&parent_key) else {
            continue;
        };
        let conflict = entries.iter().any(|existing| {
            existing.name == item.new_name
                && existing.id != item.entry.id
                && !(renaming_ids.contains(&existing.id)
                    && renamed_away.contains(&(parent_key.clone(), existing.name.clone())))
        });
        if conflict {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::NameConflict,
                    "A target name is already taken in the folder.",
                    "Rename or remove the existing item first.",
                )),
                0,
            );
        }
    }

    // Order writes so a name is freed before another item takes it (F3).
    // A cycle (e.g. A -> B, B -> A) is refused before the first write.
    let mut holder: HashMap<(Option<String>, String), usize> = HashMap::new();
    for (idx, item) in planned.iter().enumerate() {
        let parent_key = item.parent_id.as_ref().map(|id| id.0.clone());
        holder.insert((parent_key, item.entry.name.clone()), idx);
    }
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); planned.len()];
    let mut in_degree: Vec<usize> = vec![0; planned.len()];
    for (idx, item) in planned.iter().enumerate() {
        let parent_key = item.parent_id.as_ref().map(|id| id.0.clone());
        if let Some(&blocker) = holder.get(&(parent_key, item.new_name.clone()))
            && blocker != idx
        {
            after[blocker].push(idx);
            in_degree[idx] += 1;
        }
    }
    let mut ready = std::collections::VecDeque::new();
    for (idx, &deg) in in_degree.iter().enumerate() {
        if deg == 0 {
            ready.push_back(idx);
        }
    }
    let mut write_order = Vec::with_capacity(planned.len());
    while let Some(idx) = ready.pop_front() {
        write_order.push(idx);
        for &next in &after[idx] {
            in_degree[next] -= 1;
            if in_degree[next] == 0 {
                ready.push_back(next);
            }
        }
    }
    if write_order.len() < planned.len() {
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::NameConflict,
                "These renames need each other's names.",
                "Rename one of them to another name first.",
            )),
            0,
        );
    }

    if write.dry_run {
        let rows: Vec<ControlRow> = planned
            .into_iter()
            .map(|item| {
                let mut preview = item.entry;
                preview.name = item.new_name.clone();
                let new_path = join_child_path(&item.parent_path, &item.new_name);
                ControlRow::Entry(entry_row(&preview, Some(new_path), Some(item.old_path)))
            })
            .collect();
        let emitted = emit_rows_in_chunks(rows, sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }

    let mut rows_by_index: Vec<Option<ControlRow>> = vec![None; planned.len()];
    let mut had_failure = false;
    for (step, idx) in write_order.into_iter().enumerate() {
        let item = &planned[idx];
        let req_id = chunk_request_id(&write.request_id, step);
        match ctx
            .rename_entry(
                session_id,
                &req_id,
                item.entry.id.clone(),
                item.new_name.clone(),
            )
            .await
        {
            Ok(RenameOutcome::Renamed(updated)) => {
                let final_path = join_child_path(&item.parent_path, &updated.name);
                rows_by_index[idx] = Some(ControlRow::Entry(entry_row(
                    &updated,
                    Some(final_path),
                    Some(item.old_path.clone()),
                )));
            }
            Ok(RenameOutcome::NameConflict { .. }) => {
                had_failure = true;
                rows_by_index[idx] = Some(ControlRow::Item(ItemRow {
                    item: item.address.clone(),
                    code: Some(ControlErrorCode::NameConflict),
                    message: Some(fixed_message(ControlErrorCode::NameConflict).0.to_owned()),
                }));
            }
            Err(DomainError::MutationUnknown) => {
                let rows: Vec<ControlRow> = rows_by_index.into_iter().flatten().collect();
                let _ = emit_rows_in_chunks(rows, sink).await;
                return (
                    ControlOutcome::Error(
                        unknown_outcome_error(ctx, session_id, &req_id, None).await,
                    ),
                    0,
                );
            }
            Err(error) => {
                had_failure = true;
                let code = map_domain_error(error);
                rows_by_index[idx] = Some(ControlRow::Item(ItemRow {
                    item: item.address.clone(),
                    code: Some(code),
                    message: Some(fixed_message(code).0.to_owned()),
                }));
            }
        }
    }

    let rows: Vec<ControlRow> = rows_by_index.into_iter().flatten().collect();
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

fn entry_row(entry: &DriveEntry, path: Option<String>, old_path: Option<String>) -> EntryRow {
    EntryRow {
        id: Some(entry.id.0.clone()),
        name: entry.name.clone(),
        category: entry.category,
        path,
        size_bytes: entry.size_bytes,
        modified_at: entry.modified_at.clone(),
        purge_at: None,
        old_path,
        starred: Some(entry.starred),
    }
}

fn detail_head(detail: &DriveEntryDetail) -> DriveEntryHead {
    DriveEntryHead {
        id: detail.entry.id.clone(),
        parent_id: detail_parent_id(detail),
        name: detail.entry.name.clone(),
        kind: detail.entry.kind,
    }
}

fn is_same_or_descendant(folder_id: &EntryId, target_detail: Option<&DriveEntryDetail>) -> bool {
    let Some(target) = target_detail else {
        return false;
    };
    target.entry.id == *folder_id
        || target
            .location_path
            .iter()
            .any(|ancestor| ancestor.id.as_ref() == Some(folder_id))
}

fn validate_new_name(name: &str) -> Result<(), ControlError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.chars().any(char::is_control)
    {
        return Err(ControlError::new(
            ControlErrorCode::Usage,
            "Invalid item name.",
            "Provide a non-empty name without path separators or control characters.",
        ));
    }
    Ok(())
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

// reuse-ignore: fetches optional DriveContext receipt before delegating to common::outcome_unknown_error
pub(super) async fn unknown_outcome_error(
    ctx: &dyn DriveContext,
    session_id: &str,
    request_id: &str,
    known_receipt: Option<&MutationReceiptId>,
) -> ControlError {
    let receipt = match known_receipt {
        Some(receipt) => Some(receipt.clone()),
        None => ctx.pending_receipt(session_id, request_id).await.ok(),
    };
    super::common::outcome_unknown_error("Check the drive before trying again.", receipt)
}

#[cfg(test)]
mod tests;

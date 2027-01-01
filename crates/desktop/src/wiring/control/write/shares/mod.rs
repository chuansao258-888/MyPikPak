//! CLI-R18 shares commands (list, info, create, view, save).
//! Revoking a share does not exist in this wiring (CLI-R7).
//! Share links and passcodes appear only in the reply, never in logs or errors.

use std::sync::Arc;

use mypikpak_core::{
    drive::{
        DriveService,
        resolve::{ResolveError, ResolvedPath},
    },
    search::SearchService,
    share::{ResolvedShare, SHARE_BATCH_MAX, SavedShare, ShareService},
};
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow,
        ControlSecret, ItemRow, ShareRow,
    },
    drive::{DrivePage, EntryId, MutationOutcome},
    error::DomainError,
    share::{
        CreatedShare, ResolveOutcome, SaveTarget, ShareDetail, ShareExpiration, ShareId,
        ShareListPage, ShareListQuery, SharePresetDays, ShareRecord, ShareSort, ShareStatusFilter,
    },
    time::CalendarDate,
};

use super::super::{
    areas::Call,
    errors::{fixed_error, to_control_error},
    read::{BoxFuture, EventSink, emit_rows_in_chunks, entry_to_row, resolve_error_to_control},
};
use crate::wiring::AppState;

/// Narrow services backing the CLI share commands. No revoke method exists.
pub trait SharesContext: Send + Sync {
    // reuse-ignore: SharesContext adapter over PathResolver::for_write
    fn resolve_for_write(
        &self,
        session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>>;

    // reuse-ignore: SharesContext adapter over ShareService::list
    fn list(
        &self,
        session_id: &str,
        query: ShareListQuery,
    ) -> BoxFuture<'_, Result<ShareListPage, DomainError>>;

    // reuse-ignore: SharesContext adapter over ShareService::get
    fn get(&self, session_id: &str, id: ShareId)
    -> BoxFuture<'_, Result<ShareDetail, DomainError>>;

    // reuse-ignore: SharesContext adapter over ShareService::create
    fn create(
        &self,
        session_id: &str,
        request_id: &str,
        entry_ids: Vec<String>,
        expiration: ShareExpiration,
        require_password: bool,
    ) -> BoxFuture<'_, Result<CreatedShare, DomainError>>;

    // reuse-ignore: SharesContext adapter over ShareService::resolve
    fn resolve(
        &self,
        session_id: &str,
        link: &str,
        passcode: Option<String>,
    ) -> BoxFuture<'_, Result<ResolvedShare, DomainError>>;

    // reuse-ignore: SharesContext adapter over ShareService::browse
    fn browse(
        &self,
        session_id: &str,
        handle: &str,
        parent: Option<EntryId>,
        cursor: Option<String>,
    ) -> BoxFuture<'_, Result<DrivePage, DomainError>>;

    // reuse-ignore: SharesContext adapter over ShareService::save
    fn save(
        &self,
        session_id: &str,
        request_id: &str,
        link: &str,
        passcode: Option<String>,
        ids: Vec<String>,
        target: SaveTarget,
    ) -> BoxFuture<'_, Result<SavedShare, DomainError>>;

    // reuse-ignore: SharesContext adapter over ShareService::pending_receipt
    fn pending_receipt(&self, session_id: &str, request_id: &str) -> Option<String>;
}

/// `AppState` adapter for CLI share commands.
pub struct AppShares {
    share: Arc<ShareService>,
    drive: Arc<DriveService>,
    search: Arc<SearchService>,
}

impl AppShares {
    // reuse-ignore: clones only the Arcs needed by write::shares
    pub fn from_state(state: &AppState) -> Self {
        Self {
            share: Arc::clone(&state.share),
            drive: Arc::clone(&state.drive),
            search: Arc::clone(&state.search),
        }
    }
}

impl SharesContext for AppShares {
    fn resolve_for_write(&self, session: &str, path: &str) -> super::common::ResolveFuture<'_> {
        super::common::resolve_for_write(&self.drive, &self.search, session, path)
    }

    fn list(
        &self,
        session_id: &str,
        query: ShareListQuery,
    ) -> BoxFuture<'_, Result<ShareListPage, DomainError>> {
        let share = Arc::clone(&self.share);
        let session_id = session_id.to_owned();
        Box::pin(async move { share.list(&session_id, query).await })
    }

    fn get(
        &self,
        session_id: &str,
        id: ShareId,
    ) -> BoxFuture<'_, Result<ShareDetail, DomainError>> {
        let share = Arc::clone(&self.share);
        let session_id = session_id.to_owned();
        Box::pin(async move { share.get(&session_id, id).await })
    }

    fn create(
        &self,
        session_id: &str,
        request_id: &str,
        entry_ids: Vec<String>,
        expiration: ShareExpiration,
        require_password: bool,
    ) -> BoxFuture<'_, Result<CreatedShare, DomainError>> {
        let share = Arc::clone(&self.share);
        let session_id = session_id.to_owned();
        let request_id = request_id.to_owned();
        Box::pin(async move {
            share
                .create(
                    &session_id,
                    &request_id,
                    entry_ids,
                    expiration,
                    require_password,
                )
                .await
        })
    }

    fn resolve(
        &self,
        session_id: &str,
        link: &str,
        passcode: Option<String>,
    ) -> BoxFuture<'_, Result<ResolvedShare, DomainError>> {
        let share = Arc::clone(&self.share);
        let session_id = session_id.to_owned();
        let link = link.to_owned();
        Box::pin(async move { share.resolve(&session_id, &link, passcode.as_deref()).await })
    }

    fn browse(
        &self,
        session_id: &str,
        handle: &str,
        parent: Option<EntryId>,
        cursor: Option<String>,
    ) -> BoxFuture<'_, Result<DrivePage, DomainError>> {
        let share = Arc::clone(&self.share);
        let session_id = session_id.to_owned();
        let handle = handle.to_owned();
        Box::pin(async move {
            share
                .browse(&session_id, &handle, parent.as_ref(), cursor.as_deref())
                .await
        })
    }

    fn save(
        &self,
        session_id: &str,
        request_id: &str,
        link: &str,
        passcode: Option<String>,
        ids: Vec<String>,
        target: SaveTarget,
    ) -> BoxFuture<'_, Result<SavedShare, DomainError>> {
        let share = Arc::clone(&self.share);
        let session_id = session_id.to_owned();
        let request_id = request_id.to_owned();
        let link = link.to_owned();
        Box::pin(async move {
            share
                .save(
                    &session_id,
                    &request_id,
                    &link,
                    passcode.as_deref(),
                    ids,
                    None,
                    target,
                )
                .await
        })
    }

    fn pending_receipt(&self, session_id: &str, request_id: &str) -> Option<String> {
        self.share
            .pending_receipt(session_id, request_id)
            .ok()
            .map(|receipt| receipt.0)
    }
}

fn parse_calendar_date(raw: &str) -> Result<CalendarDate, ControlError> {
    let trimmed = raw.trim();
    let mut parts = trimmed.split('-');
    let (Some(y), Some(m), Some(d), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(fixed_error(ControlErrorCode::Usage));
    };
    let year = y
        .parse::<i32>()
        .map_err(|_| fixed_error(ControlErrorCode::Usage))?;
    let month = m
        .parse::<u8>()
        .map_err(|_| fixed_error(ControlErrorCode::Usage))?;
    let day = d
        .parse::<u8>()
        .map_err(|_| fixed_error(ControlErrorCode::Usage))?;
    let date = CalendarDate::new(year, month, day);
    if !date.is_valid() {
        return Err(fixed_error(ControlErrorCode::Usage));
    }
    Ok(date)
}

// reuse-ignore: CLI control handler/adapter for parse_expiration; distinct from ShareExpiration
fn parse_expiration(
    days: Option<u32>,
    until: Option<&str>,
) -> Result<ShareExpiration, ControlError> {
    match (days, until) {
        (Some(_), Some(_)) => Err(ControlError::new(
            ControlErrorCode::Usage,
            "Use either --days or --until, not both.",
            "Pass only one expiration flag.",
        )),
        (Some(7), None) => Ok(ShareExpiration::Preset {
            days: SharePresetDays::Seven,
        }),
        (Some(14), None) => Ok(ShareExpiration::Preset {
            days: SharePresetDays::Fourteen,
        }),
        (Some(30), None) => Ok(ShareExpiration::Preset {
            days: SharePresetDays::Thirty,
        }),
        (Some(_), None) => Err(ControlError::new(
            ControlErrorCode::Usage,
            "Supported --days values are 7, 14, or 30.",
            "Pass 7, 14, 30, or --until YYYY-MM-DD.",
        )),
        (None, Some(raw)) => Ok(ShareExpiration::Custom {
            date: parse_calendar_date(raw)?,
        }),
        (None, None) => Ok(ShareExpiration::Forever),
    }
}

fn share_record_row(record: ShareRecord) -> ShareRow {
    ShareRow {
        id: record.id.0,
        name: record.name,
        link: None,
        passcode: None,
        status: record.status.label_key().to_owned(),
        expires: record.expiration_display_label,
        created_at: record.created_at,
        files: record.file_count,
    }
}

fn share_detail_row(detail: ShareDetail, include_passcode: bool) -> ShareRow {
    let mut row = share_record_row(detail.record);
    row.link = Some(detail.share_url);
    row.passcode = include_passcode
        .then_some(detail.passcode)
        .flatten()
        .map(ControlSecret);
    row
}

fn unknown_error_with_receipt(
    ctx: &dyn SharesContext,
    call: &Call<'_>,
    request_id: &str,
) -> ControlError {
    let mut error = fixed_error(ControlErrorCode::OutcomeUnknown);
    if let Some(receipt) = ctx.pending_receipt(call.session_id, request_id) {
        error.details = vec![receipt];
    }
    error
}

// reuse-ignore: dispatches the CLI share area onto SharesContext; no revoke exists (CLI-R7)
pub async fn run(
    ctx: &dyn SharesContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    match request {
        ControlRequest::SharesList { limit } => run_list(ctx, call, *limit, sink).await,
        ControlRequest::ShareInfo { share } => run_info(ctx, call, share, sink).await,
        ControlRequest::ShareCreate {
            write,
            items,
            days,
            until,
            password,
            confirmed,
        } => {
            run_create(
                ctx,
                call,
                &write.request_id,
                write.dry_run,
                items,
                *days,
                until.as_deref(),
                *password,
                *confirmed,
                sink,
            )
            .await
        }
        ControlRequest::ShareView {
            link,
            passcode,
            folder,
            limit,
        } => {
            run_view(
                ctx,
                call,
                link,
                passcode.as_ref().map(|s| s.0.as_str()),
                folder.as_deref(),
                *limit,
                sink,
            )
            .await
        }
        ControlRequest::ShareSave {
            write,
            link,
            passcode,
            ids,
            folder,
        } => {
            run_save(
                ctx,
                call,
                &write.request_id,
                write.dry_run,
                link,
                passcode.as_ref().map(|s| s.0.as_str()),
                ids,
                folder.as_deref(),
                sink,
            )
            .await
        }
        _ => (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        ),
    }
}

// reuse-ignore: CLI control handler/adapter for run_list; distinct from run
async fn run_list(
    ctx: &dyn SharesContext,
    call: &Call<'_>,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let cap = crate::wiring::control::read::list_cap(limit);
    let mut rows = Vec::new();
    let mut cursor = None;
    let mut more = false;
    loop {
        let query = ShareListQuery {
            cursor,
            filter: ShareStatusFilter::All,
            sort: ShareSort::Created,
        };
        let page = match ctx.list(call.session_id, query).await {
            Ok(page) => page,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        for record in page.items {
            if rows.len() >= cap {
                more = true;
                break;
            }
            rows.push(ControlRow::Share(share_record_row(record)));
        }
        if more {
            break;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    super::common::finish_listed(rows, more, sink).await
}

// reuse-ignore: CLI control handler/adapter for run_info; distinct from run_star
async fn run_info(
    ctx: &dyn SharesContext,
    call: &Call<'_>,
    share: &str,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let trimmed = share.trim();
    if trimmed.is_empty() {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
            0,
        );
    }
    let detail = match ctx.get(call.session_id, ShareId(trimmed.to_owned())).await {
        Ok(detail) => detail,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let emitted = emit_rows_in_chunks(
        vec![ControlRow::Share(share_detail_row(detail, false))],
        sink,
    )
    .await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more: false,
        }),
        emitted,
    )
}

#[allow(clippy::too_many_arguments)]
// reuse-ignore: CLI control handler/adapter for run_create; distinct from run_star
async fn run_create(
    ctx: &dyn SharesContext,
    call: &Call<'_>,
    request_id: &str,
    dry_run: bool,
    items: &[String],
    days: Option<u32>,
    until: Option<&str>,
    password: bool,
    confirmed: bool,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    if let Some(outcome) = super::common::check_batch_len(items.len(), SHARE_BATCH_MAX) {
        return (outcome, 0);
    }
    let expiration = match parse_expiration(days, until) {
        Ok(expiration) => expiration,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    if let Some(outcome) = super::common::require_confirmed(dry_run, confirmed) {
        return (outcome, 0);
    }

    let mut resolved = Vec::with_capacity(items.len());
    for item in items {
        let entry = match ctx.resolve_for_write(call.session_id, item).await {
            Ok(ResolvedPath::Entry(entry)) => entry,
            Ok(ResolvedPath::Root) => {
                return (
                    ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
                    0,
                );
            }
            Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
        };
        resolved.push(entry);
    }
    if dry_run {
        let rows = resolved
            .into_iter()
            .map(|entry| ControlRow::Entry(entry_to_row(&entry, None)))
            .collect();
        return super::common::finish_written(rows, true, sink).await;
    }

    let entry_ids: Vec<String> = resolved.into_iter().map(|entry| entry.id.0).collect();
    match ctx
        .create(call.session_id, request_id, entry_ids, expiration, password)
        .await
    {
        Ok(created) => {
            let emitted = emit_rows_in_chunks(
                vec![ControlRow::Share(share_detail_row(created, true))],
                sink,
            )
            .await;
            (
                ControlOutcome::Data(ControlData::Written {
                    rows: emitted,
                    dry_run: false,
                }),
                emitted,
            )
        }
        Err(DomainError::MutationUnknown) => (
            ControlOutcome::Error(unknown_error_with_receipt(ctx, call, request_id)),
            0,
        ),
        Err(error) => (ControlOutcome::Error(to_control_error(error)), 0),
    }
}

// reuse-ignore: CLI control handler/adapter for run_view; distinct from run
async fn run_view(
    ctx: &dyn SharesContext,
    call: &Call<'_>,
    link: &str,
    passcode: Option<&str>,
    folder: Option<&str>,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let resolved = match ctx
        .resolve(call.session_id, link, passcode.map(str::to_owned))
        .await
    {
        Ok(resolved) => resolved,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let snapshot = match resolved.outcome {
        ResolveOutcome::Ok(snapshot) => snapshot,
        ResolveOutcome::PasscodeRequired => {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Usage,
                    "This share needs a passcode.",
                    "Pass --passcode-stdin.",
                )),
                0,
            );
        }
        ResolveOutcome::Unavailable { .. } => {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::NotFound,
                    "This share is no longer available.",
                    "Check the share link and try again.",
                )),
                0,
            );
        }
    };
    let cap = crate::wiring::control::read::list_cap(limit);
    let Some(handle) = snapshot.handle.as_deref() else {
        let mut items = snapshot.items;
        let more = items.len() > cap;
        items.truncate(cap);
        let rows = items
            .into_iter()
            .map(|item| {
                ControlRow::Item(ItemRow {
                    item: item.id,
                    code: None,
                    message: Some(item.name),
                })
            })
            .collect();
        let emitted = emit_rows_in_chunks(rows, sink).await;
        return (
            ControlOutcome::Data(ControlData::Listed {
                rows: emitted,
                more,
            }),
            emitted,
        );
    };

    let parent = folder
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| EntryId(value.strip_prefix("id:").unwrap_or(value).to_owned()));
    let mut rows = Vec::new();
    let mut cursor = None;
    let mut more = false;
    loop {
        let page = match ctx
            .browse(call.session_id, handle, parent.clone(), cursor)
            .await
        {
            Ok(page) => page,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        for entry in page.items {
            if rows.len() >= cap {
                more = true;
                break;
            }
            rows.push(ControlRow::Entry(entry_to_row(&entry, None)));
        }
        if more {
            break;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    super::common::finish_listed(rows, more, sink).await
}

#[allow(clippy::too_many_arguments)]
// reuse-ignore: CLI control handler/adapter for run_save; distinct from run_star
async fn run_save(
    ctx: &dyn SharesContext,
    call: &Call<'_>,
    request_id: &str,
    dry_run: bool,
    link: &str,
    passcode: Option<&str>,
    ids: &[String],
    folder: Option<&str>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let target = match folder {
        Some(path) => match crate::wiring::control::read::resolve_folder_id(
            ctx.resolve_for_write(call.session_id, path).await,
        ) {
            Ok(Some(id)) => SaveTarget::Folder(id),
            Ok(None) => SaveTarget::Root,
            Err(error) => return (ControlOutcome::Error(error), 0),
        },
        None => SaveTarget::Landing,
    };

    let selected_ids = if ids.is_empty() {
        let resolved = match ctx
            .resolve(call.session_id, link, passcode.map(str::to_owned))
            .await
        {
            Ok(resolved) => resolved,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        match resolved.outcome {
            ResolveOutcome::Ok(snapshot) => {
                snapshot.items.into_iter().map(|item| item.id).collect()
            }
            ResolveOutcome::PasscodeRequired => {
                return (
                    ControlOutcome::Error(ControlError::new(
                        ControlErrorCode::Usage,
                        "This share needs a passcode.",
                        "Pass --passcode-stdin.",
                    )),
                    0,
                );
            }
            ResolveOutcome::Unavailable { .. } => {
                return (
                    ControlOutcome::Error(ControlError::new(
                        ControlErrorCode::NotFound,
                        "This share is no longer available.",
                        "Check the share link and try again.",
                    )),
                    0,
                );
            }
        }
    } else {
        ids.to_vec()
    };

    if dry_run {
        let rows = selected_ids
            .into_iter()
            .map(|id| {
                ControlRow::Item(ItemRow {
                    item: id,
                    code: None,
                    message: None,
                })
            })
            .collect();
        return super::common::finish_written(rows, true, sink).await;
    }

    match ctx
        .save(
            call.session_id,
            request_id,
            link,
            passcode.map(str::to_owned),
            selected_ids,
            target,
        )
        .await
    {
        Ok(saved) => {
            let mut any_unknown = false;
            let mut any_failed = false;
            let mut rows = Vec::with_capacity(saved.results.len());
            for result in saved.results {
                let (code, message) = match result.outcome {
                    MutationOutcome::Succeeded => (None, None),
                    MutationOutcome::Unknown => {
                        any_unknown = true;
                        (
                            Some(ControlErrorCode::OutcomeUnknown),
                            result.receipt.map(|receipt| receipt.0),
                        )
                    }
                    MutationOutcome::Failed => {
                        any_failed = true;
                        (
                            Some(ControlErrorCode::Failed),
                            result.code.or(Some("failed".to_owned())),
                        )
                    }
                };
                rows.push(ControlRow::Item(ItemRow {
                    item: result.entry_id.0,
                    code,
                    message,
                }));
            }
            let emitted = emit_rows_in_chunks(rows, sink).await;
            if any_unknown {
                (
                    ControlOutcome::Error(unknown_error_with_receipt(ctx, call, request_id)),
                    emitted,
                )
            } else if any_failed {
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
        Err(DomainError::MutationUnknown) => (
            ControlOutcome::Error(unknown_error_with_receipt(ctx, call, request_id)),
            0,
        ),
        Err(error) => (ControlOutcome::Error(to_control_error(error)), 0),
    }
}

#[cfg(test)]
mod tests;

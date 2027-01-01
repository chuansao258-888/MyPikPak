//! Reading commands for the control pipe (`status`, `quota`, `ls`, `info`, `search`).
//! Dispatched through traits so every command is tested without `AppState`.

pub mod info;
pub mod ls;
pub mod quota;
pub mod search;
pub mod status;

use std::{future::Future, pin::Pin};

use mypikpak_core::drive::resolve::{ResolveError, ResolvedPath};
use mypikpak_domain::{
    account::AccountQuota,
    control::{ControlError, ControlErrorCode, ControlRow, EntryRow},
    drive::{DriveEntry, DriveEntryDetail, DriveListQuery, DrivePage, EntryId},
    error::DomainError,
    limits::CONTROL_EVENT_MAX_ROWS,
    search::{SearchFilter, SearchPage},
};

use super::{
    IndexStatusSnapshot,
    errors::{fixed_error, to_control_error},
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Streams row events before the final `ControlReply` (CLI-R10).
pub trait EventSink: Send {
    /// Sends one chunk of rows. Returns `false` when the client disconnected.
    // reuse-ignore: streams one chunk of control rows; NoopSink drops them and ConnectionEventSink writes the pipe
    fn send_rows(&mut self, rows: Vec<ControlRow>) -> BoxFuture<'_, bool>;
}

/// Sink for commands that emit no row events.
pub struct NoopSink;

impl EventSink for NoopSink {
    // reuse-ignore: drops row events for commands that emit none; ConnectionEventSink writes them to the pipe
    fn send_rows(&mut self, _rows: Vec<ControlRow>) -> BoxFuture<'_, bool> {
        Box::pin(async { true })
    }
}

/// Read-only services backing the control reading commands.
pub trait ReadContext: Send + Sync {
    /// Stored index state; must never start a build (CLI-R16).
    // reuse-ignore: stored index snapshot for CLI status; SearchService::status can start a build
    fn index_status(
        &self,
        session_id: Option<&str>,
    ) -> BoxFuture<'_, Result<IndexStatusSnapshot, DomainError>>;

    /// Current account quota as shown on the account page.
    // reuse-ignore: account quota for the CLI quota command; status reads index state
    fn quota(&self, session_id: &str) -> BoxFuture<'_, Result<AccountQuota, DomainError>>;

    /// Index-first read resolution with live verification (CLI-R9).
    // reuse-ignore: CLI read path resolve through PathResolver::for_read
    fn resolve_for_read(
        &self,
        session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>>;

    /// Live directory page listing.
    // reuse-ignore: ReadContext listing used by ls; DriveService::list_directory is the page service
    fn list_directory(
        &self,
        session_id: &str,
        query: DriveListQuery,
    ) -> BoxFuture<'_, Result<DrivePage, DomainError>>;

    /// Entry detail used to build the displayed path for `info`.
    // reuse-ignore: ReadContext entry detail used by info; DriveService::get_entry is the page service
    fn get_entry(
        &self,
        session_id: &str,
        id: &EntryId,
    ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>>;

    /// Same search query service used by the search page.
    // reuse-ignore: ReadContext search used by the CLI search command; SearchService::query is the page service
    fn search_query(
        &self,
        session_id: &str,
        keyword: &str,
        filter: Option<SearchFilter>,
        cursor: Option<&str>,
    ) -> BoxFuture<'_, Result<SearchPage, DomainError>>;
}

// reuse-ignore: maps a drive entry onto a control EntryRow; DriveEntry is the service type
pub(super) fn entry_to_row(entry: &DriveEntry, path: Option<String>) -> EntryRow {
    EntryRow {
        id: entry.id.0.clone(),
        name: entry.name.clone(),
        category: entry.category,
        path,
        size_bytes: entry.size_bytes,
        modified_at: entry.modified_at.clone(),
    }
}

// reuse-ignore: builds the displayed path from a live entry detail for info
pub(super) fn detail_path(detail: &DriveEntryDetail) -> String {
    let mut path = String::new();
    for ancestor in &detail.location_path {
        path.push('/');
        path.push_str(&ancestor.name);
    }
    path.push('/');
    path.push_str(&detail.entry.name);
    path
}

// reuse-ignore: joins one child name onto a CLI folder path
pub(super) fn join_child_path(parent: &str, name: &str) -> String {
    if parent == "/" {
        format!("/{name}")
    } else {
        format!("{parent}/{name}")
    }
}

// reuse-ignore: maps ResolveError onto ControlError; map_domain_error covers DomainError
pub(super) fn resolve_error_to_control(error: ResolveError) -> ControlError {
    match error {
        ResolveError::InvalidAddress => fixed_error(ControlErrorCode::Usage),
        ResolveError::NotFound { .. } => fixed_error(ControlErrorCode::NotFound),
        ResolveError::Ambiguous { ids, .. } => {
            let joined = ids
                .iter()
                .map(|id| id.0.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            ControlError::new(
                ControlErrorCode::AmbiguousPath,
                format!("More than one item has this name (ids: {joined})."),
                "Specify the item by id:<id>.",
            )
        }
        ResolveError::Service(error) => to_control_error(error),
    }
}

/// Emits `rows` in chunks of at most `CONTROL_EVENT_MAX_ROWS` (CLI-R10).
/// Returns the number of rows sent before completion or disconnect.
// reuse-ignore: splits listed rows into CONTROL_EVENT_MAX_ROWS events (CLI-R10)
pub(super) async fn emit_rows_in_chunks(rows: Vec<ControlRow>, sink: &mut dyn EventSink) -> u64 {
    let mut sent = 0u64;
    let mut iter = rows.into_iter();
    loop {
        let chunk: Vec<ControlRow> = iter.by_ref().take(CONTROL_EVENT_MAX_ROWS).collect();
        if chunk.is_empty() {
            break;
        }
        let count = chunk.len() as u64;
        if !sink.send_rows(chunk).await {
            break;
        }
        sent += count;
    }
    sent
}

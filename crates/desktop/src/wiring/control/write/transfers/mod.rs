//! Transfers and download for the command line: snapshot, control, enqueue.
//! Download items are resolved by a live listing (`list_folder_strict`, CLI-R9).

use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Instant};

use mypikpak_core::{
    drive::DriveService,
    settings::SettingsService,
    tasks::spawn_blocking,
    transfers::{
        ControlAction, Destination, EnqueueOutcome, FolderControlAction, TransferEvent,
        TransferService, TransferSnapshot, TransferTaskView, UploadFolderJobView,
        UploadFolderJobViewState, UploadFoldersView,
    },
};
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow,
        ControlWait, ControlWrite, ItemRow, TransferRow, TransferSelection,
    },
    drive::{DriveEntry, EntryId},
    error::DomainError,
    limits::{CONTROL_LIST_DEFAULT_ROWS, CONTROL_WRITE_MAX_ITEMS},
    transfers::{TransferId, TransferKind, TransferState},
};
use tokio::sync::mpsc;

use super::super::{
    areas::Call,
    errors::{fixed_error, to_control_error},
    read::{BoxFuture, EventSink},
};
use super::wait;
use crate::{platform::pickers::DestinationRegistry, wiring::AppState};

/// Window label of destination grants issued for the command line.
const CLI_DESTINATION_WINDOW: &str = "cli";

/// Services the transfers area needs. Tests replace this with a stand-in.
pub trait TransfersContext: Send + Sync {
    // reuse-ignore: TransfersContext snapshot of the queue; TransferService::snapshot is the page service
    fn snapshot(&self, session_id: &str) -> BoxFuture<'_, Result<TransferSnapshot, DomainError>>;

    // reuse-ignore: TransfersContext folder-job listing; TransferService::upload_folders is the page service
    fn upload_folders(
        &self,
        session_id: &str,
    ) -> BoxFuture<'_, Result<UploadFoldersView, DomainError>>;

    // reuse-ignore: TransfersContext task control; TransferService::control is the page service
    fn control(
        &self,
        session_id: &str,
        action: ControlAction,
        ids: Vec<TransferId>,
    ) -> BoxFuture<'_, Result<mypikpak_core::transfers::ControlOutcome, DomainError>>;

    // reuse-ignore: TransfersContext folder-job control; TransferService::control_upload_folders is the page service
    fn control_upload_folders(
        &self,
        session_id: &str,
        action: FolderControlAction,
        job_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<UploadFoldersView, DomainError>>;

    /// CLI-R16: `false` lets held restored folder jobs go on.
    // reuse-ignore: TransfersContext hold of restored folder jobs; TransferService::hold_restored_folders is the engine flag
    fn hold_restored_folders(&self, hold: bool);

    // reuse-ignore: TransfersContext queue subscription; TransferService::subscribe is the page stream
    fn subscribe(
        &self,
        session_id: &str,
    ) -> BoxFuture<'_, Result<mpsc::Receiver<TransferEvent>, DomainError>>;

    /// Live listing of one folder: every page, unreadable row is an error (CLI-R9).
    // reuse-ignore: TransfersContext live listing for write-path resolve; DriveService::list_folder_strict is the drive listing
    fn list_folder_strict(
        &self,
        session_id: &str,
        folder: Option<EntryId>,
    ) -> BoxFuture<'_, Result<Vec<DriveEntry>, DomainError>>;

    // reuse-ignore: TransfersContext entry by id for `id:` addresses
    fn get_entry(
        &self,
        session_id: &str,
        id: EntryId,
    ) -> BoxFuture<'_, Result<DriveEntry, DomainError>>;

    // reuse-ignore: TransfersContext download enqueue; TransferService::enqueue_download is the page service
    fn enqueue_download(
        &self,
        session_id: &str,
        request_id: String,
        entry_ids: Vec<EntryId>,
        destination: Destination,
    ) -> BoxFuture<'_, Result<EnqueueOutcome, DomainError>>;

    // reuse-ignore: TransfersContext destination grant; DestinationRegistry::issue is the page grant
    fn issue_destination(
        &self,
        session_id: &str,
        path: PathBuf,
        label: String,
    ) -> BoxFuture<'_, Result<Destination, DomainError>>;

    // reuse-ignore: TransfersContext settings download folder; SettingsService::default_download_directory is the page default
    fn default_download_folder(
        &self,
        session_id: &str,
    ) -> BoxFuture<'_, Result<(PathBuf, String), DomainError>>;

    // reuse-ignore: TransfersContext folder existence check; the page picker only grants an existing folder
    fn folder_exists(&self, path: PathBuf) -> BoxFuture<'_, bool>;

    /// Monotonic milliseconds for `--follow` throttle (BE-R7).
    // reuse-ignore: TransfersContext monotonic clock for follow throttle; wiring::monotonic_now is the desktop clock
    fn monotonic_ms(&self) -> u64;
}

/// Adapter from `AppState` to [`TransfersContext`].
pub struct AppTransfers {
    transfer: Arc<TransferService>,
    drive: Arc<DriveService>,
    destinations: Arc<DestinationRegistry>,
    settings: Arc<SettingsService>,
    origin: Instant,
}

impl AppTransfers {
    // reuse-ignore: clones AppState Arcs for the transfers area; AppReadContext clones the read services
    pub fn from_state(state: &AppState) -> Self {
        Self {
            transfer: Arc::clone(&state.transfer),
            drive: Arc::clone(&state.drive),
            destinations: Arc::clone(&state.destinations),
            settings: Arc::clone(&state.settings),
            origin: crate::wiring::monotonic_now(),
        }
    }
}

impl TransfersContext for AppTransfers {
    // reuse-ignore: AppTransfers adapter over TransferService::snapshot
    fn snapshot(&self, session_id: &str) -> BoxFuture<'_, Result<TransferSnapshot, DomainError>> {
        let transfer = Arc::clone(&self.transfer);
        let session_id = session_id.to_owned();
        Box::pin(async move { transfer.snapshot(&session_id).await })
    }

    // reuse-ignore: AppTransfers adapter over TransferService::upload_folders
    fn upload_folders(
        &self,
        session_id: &str,
    ) -> BoxFuture<'_, Result<UploadFoldersView, DomainError>> {
        let transfer = Arc::clone(&self.transfer);
        let session_id = session_id.to_owned();
        Box::pin(async move { transfer.upload_folders(&session_id).await })
    }

    // reuse-ignore: AppTransfers adapter over TransferService::control
    fn control(
        &self,
        session_id: &str,
        action: ControlAction,
        ids: Vec<TransferId>,
    ) -> BoxFuture<'_, Result<mypikpak_core::transfers::ControlOutcome, DomainError>> {
        let transfer = Arc::clone(&self.transfer);
        let session_id = session_id.to_owned();
        Box::pin(async move { transfer.control(&session_id, action, ids).await })
    }

    // reuse-ignore: AppTransfers adapter over TransferService::control_upload_folders
    fn control_upload_folders(
        &self,
        session_id: &str,
        action: FolderControlAction,
        job_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<UploadFoldersView, DomainError>> {
        let transfer = Arc::clone(&self.transfer);
        let session_id = session_id.to_owned();
        Box::pin(async move {
            transfer
                .control_upload_folders(&session_id, action, job_ids)
                .await
        })
    }

    // reuse-ignore: AppTransfers adapter over TransferService::hold_restored_folders
    fn hold_restored_folders(&self, hold: bool) {
        self.transfer.hold_restored_folders(hold);
    }

    // reuse-ignore: AppTransfers adapter over TransferService::subscribe
    fn subscribe(
        &self,
        session_id: &str,
    ) -> BoxFuture<'_, Result<mpsc::Receiver<TransferEvent>, DomainError>> {
        let transfer = Arc::clone(&self.transfer);
        let session_id = session_id.to_owned();
        Box::pin(async move { transfer.subscribe(&session_id).await })
    }

    // reuse-ignore: AppTransfers adapter over DriveService::list_folder_strict
    fn list_folder_strict(
        &self,
        session_id: &str,
        folder: Option<EntryId>,
    ) -> BoxFuture<'_, Result<Vec<DriveEntry>, DomainError>> {
        let drive = Arc::clone(&self.drive);
        let session_id = session_id.to_owned();
        Box::pin(async move { drive.list_folder_strict(&session_id, folder.as_ref()).await })
    }

    // reuse-ignore: AppTransfers adapter over DriveService::get_entry
    fn get_entry(
        &self,
        session_id: &str,
        id: EntryId,
    ) -> BoxFuture<'_, Result<DriveEntry, DomainError>> {
        let drive = Arc::clone(&self.drive);
        let session_id = session_id.to_owned();
        Box::pin(async move {
            drive
                .get_entry(&session_id, &id)
                .await
                .map(|detail| detail.entry)
        })
    }

    // reuse-ignore: AppTransfers adapter over TransferService::enqueue_download
    fn enqueue_download(
        &self,
        session_id: &str,
        request_id: String,
        entry_ids: Vec<EntryId>,
        destination: Destination,
    ) -> BoxFuture<'_, Result<EnqueueOutcome, DomainError>> {
        let transfer = Arc::clone(&self.transfer);
        let session_id = session_id.to_owned();
        Box::pin(async move {
            transfer
                .enqueue_download(&session_id, &request_id, entry_ids, destination)
                .await
        })
    }

    // reuse-ignore: AppTransfers adapter over DestinationRegistry::issue and resolve
    fn issue_destination(
        &self,
        session_id: &str,
        path: PathBuf,
        label: String,
    ) -> BoxFuture<'_, Result<Destination, DomainError>> {
        let destinations = Arc::clone(&self.destinations);
        let session_id = session_id.to_owned();
        Box::pin(async move {
            let token = destinations.issue(CLI_DESTINATION_WINDOW, &session_id, path, label);
            destinations.resolve(&token, CLI_DESTINATION_WINDOW, &session_id)
        })
    }

    // reuse-ignore: AppTransfers adapter over SettingsService::default_download_directory
    fn default_download_folder(
        &self,
        session_id: &str,
    ) -> BoxFuture<'_, Result<(PathBuf, String), DomainError>> {
        let settings = Arc::clone(&self.settings);
        let session_id = session_id.to_owned();
        Box::pin(async move {
            let resolved = settings.default_download_directory(&session_id).await?;
            Ok((PathBuf::from(resolved.path.0), resolved.label))
        })
    }

    // reuse-ignore: AppTransfers checks that the download folder is a directory
    fn folder_exists(&self, path: PathBuf) -> BoxFuture<'_, bool> {
        Box::pin(async move { spawn_blocking(move || path.is_dir()).await.unwrap_or(false) })
    }

    // reuse-ignore: AppTransfers elapsed milliseconds from the desktop monotonic clock
    fn monotonic_ms(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// Handles `transfers` and `download`. Another variant answers `unknown_request`.
// reuse-ignore: transfers-area dispatch; read::ls::run is the listing command of the same pipe
pub async fn run(
    ctx: &dyn TransfersContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    match request {
        ControlRequest::TransfersList { state, limit } => {
            list(ctx, call, state.as_deref(), *limit, sink).await
        }
        ControlRequest::TransfersPause { write, transfers } => {
            control_selection(ctx, call, write, transfers, ControlAction::Pause, sink).await
        }
        ControlRequest::TransfersResume { write, transfers } => {
            resume(ctx, call, write, transfers, sink).await
        }
        ControlRequest::TransfersCancel {
            write,
            transfers,
            confirmed,
        } => {
            if let Some(outcome) = super::common::require_confirmed(write.dry_run, *confirmed) {
                return (outcome, 0);
            }
            control_selection(ctx, call, write, transfers, ControlAction::Cancel, sink).await
        }
        ControlRequest::Download {
            write,
            items,
            local_folder,
            wait: wait_mode,
        } => {
            download(
                ctx,
                call,
                write,
                items,
                local_folder.as_deref(),
                *wait_mode,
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

// reuse-ignore: lists the transfer queue for the CLI; TransferService::snapshot is the page read
async fn list(
    ctx: &dyn TransfersContext,
    call: &Call<'_>,
    state: Option<&str>,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let mut rows = match queue_rows(ctx, call.session_id, state).await {
        Ok(rows) => rows,
        Err(error) => return (service_error(error), 0),
    };
    let cap = limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let more = rows.len() > cap;
    rows.truncate(cap);
    let emitted = emit_rows(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more,
        }),
        emitted,
    )
}

// reuse-ignore: CLI resume of chosen transfers or every held job; TransferService::control is the page action
async fn resume(
    ctx: &dyn TransfersContext,
    call: &Call<'_>,
    write: &ControlWrite,
    transfers: &TransferSelection,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    control_selection(ctx, call, write, transfers, ControlAction::Resume, sink).await
}

// reuse-ignore: CLI control handler/adapter for control_selection; distinct from for_transfers
async fn control_selection(
    ctx: &dyn TransfersContext,
    call: &Call<'_>,
    write: &ControlWrite,
    transfers: &TransferSelection,
    action: ControlAction,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let snapshot = match ctx.snapshot(call.session_id).await {
        Ok(snapshot) => snapshot,
        Err(error) => return (service_error(error), 0),
    };
    let folders = match ctx.upload_folders(call.session_id).await {
        Ok(folders) => folders,
        Err(error) => return (service_error(error), 0),
    };

    let known_tasks: HashSet<String> = snapshot
        .tasks
        .iter()
        .map(|task| task.transfer_id.0.clone())
        .collect();
    let known_jobs: HashSet<String> = folders.jobs.iter().map(|job| job.job_id.clone()).collect();

    let (task_ids, job_ids, missing) = match transfers {
        TransferSelection::All => (
            snapshot
                .tasks
                .iter()
                .map(|task| task.transfer_id.clone())
                .collect::<Vec<_>>(),
            folders
                .jobs
                .iter()
                .map(|job| job.job_id.clone())
                .collect::<Vec<_>>(),
            Vec::new(),
        ),
        TransferSelection::Ids(ids) => {
            if ids.is_empty() {
                return (
                    ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
                    0,
                );
            }
            if ids.len() > CONTROL_WRITE_MAX_ITEMS {
                return (too_many(ids.len()), 0);
            }
            let mut task_ids = Vec::new();
            let mut job_ids = Vec::new();
            let mut missing = Vec::new();
            let mut seen = HashSet::new();
            for id in ids {
                if !seen.insert(id.clone()) {
                    continue;
                }
                if known_tasks.contains(id) {
                    task_ids.push(TransferId(id.clone()));
                } else if known_jobs.contains(id) {
                    job_ids.push(id.clone());
                } else {
                    missing.push(id.clone());
                }
            }
            (task_ids, job_ids, missing)
        }
    };

    if write.dry_run {
        let mut rows: Vec<ControlRow> = snapshot
            .tasks
            .iter()
            .filter(|task| task_ids.iter().any(|id| id.0 == task.transfer_id.0))
            .map(|task| ControlRow::Transfer(task_to_row(task)))
            .collect();
        rows.extend(
            folders
                .jobs
                .iter()
                .filter(|job| job_ids.iter().any(|id| id == &job.job_id))
                .map(|job| ControlRow::Transfer(job_to_row(job))),
        );
        rows.extend(missing.iter().map(|id| missing_item(id)));
        let emitted = emit_rows(rows, sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }

    if matches!(action, ControlAction::Resume) && matches!(transfers, TransferSelection::All) {
        ctx.hold_restored_folders(false);
    }

    let mut rows = Vec::new();
    let mut skipped = 0;
    if !task_ids.is_empty() {
        match ctx.control(call.session_id, action, task_ids.clone()).await {
            Ok(outcome) => {
                skipped = outcome.skipped_count;
                rows.extend(
                    outcome
                        .snapshot
                        .tasks
                        .iter()
                        .filter(|task| task_ids.contains(&task.transfer_id))
                        .map(|task| ControlRow::Transfer(task_to_row(task))),
                );
            }
            Err(error) => return (service_error(error), 0),
        }
    }
    if !job_ids.is_empty() {
        let folder_action = match action {
            ControlAction::Pause => FolderControlAction::Pause,
            ControlAction::Resume => FolderControlAction::Resume,
            ControlAction::Cancel => FolderControlAction::Cancel,
            ControlAction::Retry => FolderControlAction::RetryFailed,
        };
        match ctx
            .control_upload_folders(call.session_id, folder_action, job_ids.clone())
            .await
        {
            Ok(view) => rows.extend(
                view.jobs
                    .iter()
                    .filter(|job| job_ids.contains(&job.job_id))
                    .map(|job| ControlRow::Transfer(job_to_row(job))),
            ),
            Err(error) => return (service_error(error), 0),
        }
    }
    let successes = rows.len();
    rows.extend(missing.iter().map(|id| missing_item(id)));
    let emitted = emit_rows(rows, sink).await;
    if missing.is_empty() && skipped == 0 {
        (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: false,
            }),
            emitted,
        )
    } else {
        let mut error = ControlError::new(
            if successes == 0 && skipped == 0 {
                ControlErrorCode::NotFound
            } else {
                ControlErrorCode::PartFailed
            },
            "Some transfers were not changed.",
            "Inspect the selected transfers in the queue.",
        );
        error.details = missing;
        if skipped > 0 {
            error
                .details
                .push(format!("{skipped} skipped by the service"));
        }
        (ControlOutcome::Error(error), emitted)
    }
}

// reuse-ignore: CLI download enqueue after live resolve; TransferService::enqueue_download is the page write
async fn download(
    ctx: &dyn TransfersContext,
    call: &Call<'_>,
    write: &ControlWrite,
    items: &[String],
    local_folder: Option<&str>,
    wait_mode: ControlWait,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    if let Some(outcome) = super::common::check_batch_len(items.len(), CONTROL_WRITE_MAX_ITEMS) {
        return (outcome, 0);
    }

    let mut resolved = Vec::new();
    let mut failed = Vec::new();
    for item in items {
        match resolve_write_item(ctx, call.session_id, item).await {
            Ok(entry) => resolved.push((item.clone(), entry)),
            Err(error) => failed.push((item.clone(), error)),
        }
    }
    if let Some((_, error)) = failed
        .iter()
        .find(|(_, error)| error.code == ControlErrorCode::AmbiguousPath)
    {
        return (ControlOutcome::Error(error.clone()), 0);
    }
    if resolved.is_empty() {
        let error = failed
            .first()
            .map(|(_, error)| error.clone())
            .unwrap_or_else(|| fixed_error(ControlErrorCode::NotFound));
        return (ControlOutcome::Error(error), 0);
    }

    let (folder, label) = match destination_folder(ctx, call.session_id, local_folder).await {
        Ok(pair) => pair,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };

    if write.dry_run {
        let mut rows: Vec<ControlRow> = resolved
            .iter()
            .map(|(item, entry)| {
                ControlRow::Entry(mypikpak_domain::control::EntryRow {
                    id: Some(entry.id.0.clone()),
                    name: entry.name.clone(),
                    category: entry.category,
                    path: item.starts_with('/').then(|| item.clone()),
                    size_bytes: entry.size_bytes,
                    modified_at: entry.modified_at.clone(),
                    purge_at: None,
                    old_path: None,
                    starred: Some(entry.starred),
                })
            })
            .collect();
        rows.extend(failed.iter().map(|(item, error)| item_failure(item, error)));
        let emitted = emit_rows(rows, sink).await;
        if !failed.is_empty() {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::PartFailed,
                    "Some items could not be resolved.",
                    "Inspect the item rows.",
                )),
                emitted,
            );
        }
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }

    let destination = match ctx.issue_destination(call.session_id, folder, label).await {
        Ok(destination) => destination,
        Err(error) => return (service_error(error), 0),
    };
    let entry_ids: Vec<EntryId> = resolved.iter().map(|(_, entry)| entry.id.clone()).collect();
    let outcome = match ctx
        .enqueue_download(
            call.session_id,
            write.request_id.clone(),
            entry_ids,
            destination,
        )
        .await
    {
        Ok(outcome) => outcome,
        Err(error) => {
            let mut result = service_error(error);
            if let ControlOutcome::Error(ref mut error) = result
                && error.code == ControlErrorCode::OutcomeUnknown
            {
                error.details.push(write.request_id.clone());
            }
            return (result, 0);
        }
    };

    let ids: Vec<String> = outcome
        .accepted_transfer_ids
        .iter()
        .map(|id| id.0.clone())
        .collect();
    let (wait_outcome, wait_rows) = wait::for_transfers(ctx, call, &ids, wait_mode, sink).await;

    let mut extra = failed
        .iter()
        .map(|(item, error)| item_failure(item, error))
        .collect::<Vec<_>>();
    extra.extend(outcome.partial_failures.iter().map(|failure| {
        ControlRow::Item(ItemRow {
            item: failure.entry_id.0.clone(),
            code: Some(ControlErrorCode::Failed),
            message: Some(failure.code.clone()),
        })
    }));
    if outcome.skipped_existing_count > 0 {
        extra.push(ControlRow::Item(ItemRow {
            item: "skipped_existing".to_owned(),
            code: None,
            message: Some(outcome.skipped_existing_count.to_string()),
        }));
    }
    let extra_count = emit_rows(extra, sink).await;
    let rows = wait_rows + extra_count;

    if !failed.is_empty() || !outcome.partial_failures.is_empty() {
        match wait_outcome {
            ControlOutcome::Error(error) if error.code != ControlErrorCode::PartFailed => {
                return (ControlOutcome::Error(error), rows);
            }
            _ => {
                let mut error = ControlError::new(
                    ControlErrorCode::PartFailed,
                    "Part of the download failed.",
                    "Inspect the error details for the affected items.",
                );
                error.details = failed
                    .iter()
                    .map(|(item, _)| item.clone())
                    .chain(
                        outcome
                            .partial_failures
                            .iter()
                            .map(|failure| failure.entry_id.0.clone()),
                    )
                    .collect();
                return (ControlOutcome::Error(error), rows);
            }
        }
    }
    (wait_outcome, rows)
}

async fn destination_folder(
    ctx: &dyn TransfersContext,
    session_id: &str,
    local_folder: Option<&str>,
) -> Result<(PathBuf, String), ControlError> {
    let (path, label) = if let Some(raw) = local_folder {
        let path = PathBuf::from(raw);
        if !path.is_absolute() {
            return Err(fixed_error(ControlErrorCode::Usage));
        }
        let label = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "下载".to_owned());
        (path, label)
    } else {
        ctx.default_download_folder(session_id)
            .await
            .map_err(to_control_error)?
    };
    if !path.is_absolute() {
        return Err(fixed_error(ControlErrorCode::Usage));
    }
    if !ctx.folder_exists(path.clone()).await {
        return Err(ControlError::new(
            ControlErrorCode::Failed,
            "The download folder does not exist.",
            "Create the folder or choose another one.",
        ));
    }
    Ok((path, label))
}

// reuse-ignore: CLI control handler/adapter for resolve_write_item; distinct from resolve
async fn resolve_write_item(
    ctx: &dyn TransfersContext,
    session_id: &str,
    address: &str,
) -> Result<DriveEntry, ControlError> {
    if address.chars().any(char::is_control) {
        return Err(fixed_error(ControlErrorCode::Usage));
    }
    if let Some(id) = address.strip_prefix("id:") {
        if id.is_empty() {
            return Err(fixed_error(ControlErrorCode::Usage));
        }
        return ctx
            .get_entry(session_id, EntryId(id.to_owned()))
            .await
            .map_err(to_control_error);
    }
    if address == "/" {
        return Err(fixed_error(ControlErrorCode::Usage));
    }
    let segments = mypikpak_core::drive::resolve::parse_drive_path(address)
        .ok_or_else(|| fixed_error(ControlErrorCode::Usage))?;
    let mut parent = None;
    let mut found = None;
    for (index, segment) in segments.iter().enumerate() {
        let listing = ctx
            .list_folder_strict(session_id, parent.clone())
            .await
            .map_err(to_control_error)?;
        let matches: Vec<DriveEntry> = listing
            .into_iter()
            .filter(|entry| entry.name == *segment)
            .collect();
        if matches.is_empty() {
            return Err(fixed_error(ControlErrorCode::NotFound));
        }
        if matches.len() > 1 {
            let mut error = fixed_error(ControlErrorCode::AmbiguousPath);
            error.details = matches.iter().map(|entry| entry.id.0.clone()).collect();
            error.message = format!(
                "More than one item has this name (ids: {}).",
                error.details.join(", ")
            );
            return Err(error);
        }
        let entry = matches
            .into_iter()
            .next()
            .ok_or_else(|| fixed_error(ControlErrorCode::NotFound))?;
        if index + 1 < segments.len() {
            if entry.kind != mypikpak_domain::drive::EntryKind::Folder {
                return Err(fixed_error(ControlErrorCode::NotFound));
            }
            parent = Some(entry.id.clone());
        }
        found = Some(entry);
    }
    found.ok_or_else(|| fixed_error(ControlErrorCode::Usage))
}

fn matches_transfer_state(filter: Option<&str>, state: TransferState) -> bool {
    match filter {
        None => true,
        Some("waiting") => state == TransferState::Queued,
        Some("running") => state == TransferState::Running,
        Some("paused") => state == TransferState::Paused,
        Some("failed") => state == TransferState::Failed,
        Some("completed") => state == TransferState::Completed,
        Some("open") => state != TransferState::Completed,
        Some(_) => false,
    }
}

// reuse-ignore: lists the queue once; for_transfers waits for the end of chosen transfers
async fn queue_rows(
    ctx: &dyn TransfersContext,
    session_id: &str,
    state_filter: Option<&str>,
) -> Result<Vec<ControlRow>, DomainError> {
    let snapshot = ctx.snapshot(session_id).await?;
    let folders = ctx.upload_folders(session_id).await?;
    let mut keyed: Vec<(bool, u64, ControlRow)> = snapshot
        .tasks
        .iter()
        .map(|task| {
            let row = task_to_row(task);
            let done = row.state == TransferState::Completed;
            let order = task.completed_at_ms.unwrap_or(u64::MAX);
            (done, order, ControlRow::Transfer(row))
        })
        .chain(folders.jobs.iter().map(|job| {
            let row = job_to_row(job);
            let done = row.state == TransferState::Completed;
            (done, u64::MAX, ControlRow::Transfer(row))
        }))
        .filter(|(_, _, row)| match row {
            ControlRow::Transfer(transfer) => matches_transfer_state(state_filter, transfer.state),
            _ => false,
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    Ok(keyed.into_iter().map(|(_, _, row)| row).collect())
}

pub(super) fn task_to_row(task: &TransferTaskView) -> TransferRow {
    TransferRow {
        id: task.transfer_id.0.clone(),
        name: task.name.clone(),
        kind: if task.upload.is_some() {
            TransferKind::Upload
        } else {
            TransferKind::Download
        },
        state: task.state,
        done_bytes: if task.state == TransferState::Completed {
            task.total_bytes.unwrap_or(task.transferred_bytes)
        } else {
            task.transferred_bytes
        },
        total_bytes: task.total_bytes,
        error_code: task.error_code.clone(),
        entry_id: if task.upload.is_none() {
            Some(task.source_entry_id.0.clone())
        } else {
            None
        },
    }
}

pub(super) fn job_to_row(job: &UploadFolderJobView) -> TransferRow {
    let state = if job.state == UploadFolderJobViewState::Done && job.files_failed > 0 {
        TransferState::Failed
    } else {
        job_state(job.state)
    };
    TransferRow {
        id: job.job_id.clone(),
        name: job.name.clone(),
        kind: TransferKind::Upload,
        state,
        done_bytes: if state == TransferState::Completed {
            job.bytes_total.unwrap_or(job.bytes_done)
        } else {
            job.bytes_done
        },
        total_bytes: job.bytes_total,
        error_code: job.reason.clone(),
        entry_id: None,
    }
}

fn job_state(state: UploadFolderJobViewState) -> TransferState {
    match state {
        UploadFolderJobViewState::Counting | UploadFolderJobViewState::Waiting => {
            TransferState::Queued
        }
        UploadFolderJobViewState::Running => TransferState::Running,
        UploadFolderJobViewState::Paused => TransferState::Paused,
        UploadFolderJobViewState::Stopped => TransferState::Removed,
        UploadFolderJobViewState::Done => TransferState::Completed,
    }
}

pub(super) fn wait_ended(state: TransferState) -> bool {
    matches!(
        state,
        TransferState::Completed
            | TransferState::Failed
            | TransferState::Removed
            | TransferState::Paused
    )
}

fn missing_item(id: &str) -> ControlRow {
    ControlRow::Item(ItemRow {
        item: id.to_owned(),
        code: Some(ControlErrorCode::NotFound),
        message: Some("The transfer was not found.".to_owned()),
    })
}

fn item_failure(item: &str, error: &ControlError) -> ControlRow {
    ControlRow::Item(ItemRow {
        item: item.to_owned(),
        code: Some(error.code),
        message: Some(error.message.clone()),
    })
}

fn too_many(count: usize) -> ControlOutcome {
    ControlOutcome::Error(super::common::over_limit_error(
        CONTROL_WRITE_MAX_ITEMS,
        count,
    ))
}

fn service_error(error: DomainError) -> ControlOutcome {
    if matches!(
        error,
        DomainError::OutcomeUnknown | DomainError::MutationUnknown
    ) {
        let mut mapped = to_control_error(error);
        mapped.hint = "Check the transfer queue before trying again.".to_owned();
        return ControlOutcome::Error(mapped);
    }
    ControlOutcome::Error(to_control_error(error))
}

pub(super) use super::super::read::emit_rows_in_chunks as emit_rows;

#[cfg(test)]
mod tests;

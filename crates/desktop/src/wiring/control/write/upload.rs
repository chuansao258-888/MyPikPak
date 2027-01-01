//! CLI `upload` command (CLI-R8, CLI-R9, CLI-R12, CLI-R14, CLI-R17).
//! Validates local paths, checks target folder names live, never overwrites,
//! uses exclusive grants never shared with open dialogs, and waits through
//! `super::wait::for_transfers`.

use std::{collections::HashMap, fs, path::PathBuf, sync::Arc};

use mypikpak_core::{
    drive::{DriveService, resolve::ResolveError},
    search::SearchService,
    tasks::TaskRegistry,
    transfers::{
        ConflictDecision, TransferService, UPLOAD_ENQUEUE_OPERATION, UploadEnqueueOutcome,
        UploadInput, ports::SourceGrants as _, resolve_conflicts,
    },
};
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow,
        ControlWait, ItemRow,
    },
    drive::{DriveEntry, EntryId},
    error::DomainError,
    limits::CONTROL_WRITE_MAX_ITEMS as MAX_CLI_UPLOAD_PATHS,
    transfers::{SourceGrantId, UploadCandidate},
};

use crate::{
    platform::upload_fs::{NativeSources, scan_dropped_paths},
    wiring::{
        AppState,
        control::{
            areas::Call,
            errors::{fixed_error, to_control_error},
            read::{BoxFuture, EventSink, emit_rows_in_chunks, resolve_error_to_control},
        },
    },
};

use super::transfers::{AppTransfers, TransfersContext};

/// One local item ready to be uploaded after conflict resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedUpload {
    pub path: PathBuf,
    pub target_name: String,
}

/// Per-path admission summary returned by `UploadContext::enqueue` (F13).
/// Ordered to match the `plan: Vec<PlannedUpload>` passed in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnqueuedPath {
    /// Transfer ids (`upload_id`) or folder job ids (`fj-...`) to wait on.
    pub wait_ids: Vec<String>,
    /// Files (or folder job / empty dir) admitted for this planned path.
    pub admitted: u32,
    /// Items or files refused with an `error_code` for this planned path.
    pub refused: u32,
    /// First `error_code` string seen among the refusals for this path.
    pub first_error_code: Option<String>,
}

/// Maps `UploadEnqueueOutcome` back onto the planned paths by `source_grant_id`
/// instead of list position (F13). Accepted folder jobs are matched in order
/// to `outcome.folders`.
// reuse-ignore: CLI control handler/adapter for summarize_enqueue_outcome; distinct from enqueue_upload_with_folders
fn summarize_enqueue_outcome(
    grants: &[SourceGrantId],
    outcome: &UploadEnqueueOutcome,
) -> Vec<EnqueuedPath> {
    let grant_index: HashMap<&SourceGrantId, usize> = grants
        .iter()
        .enumerate()
        .map(|(index, grant)| (grant, index))
        .collect();
    let mut summaries = vec![EnqueuedPath::default(); grants.len()];
    let mut folder_jobs = outcome.folders.iter();

    for item in &outcome.admission.items {
        let Some(&index) = grant_index.get(&item.candidate.source_grant_id) else {
            continue;
        };
        let entry = &mut summaries[index];
        if let Some(error_code) = item.error_code.as_deref() {
            entry.refused = entry.refused.saturating_add(1);
            entry
                .first_error_code
                .get_or_insert_with(|| error_code.to_owned());
        } else if let Some(upload_id) = item.upload_id.as_ref() {
            entry.admitted = entry.admitted.saturating_add(1);
            entry.wait_ids.push(upload_id.0.clone());
        } else if item.empty_directory {
            entry.admitted = entry.admitted.saturating_add(1);
        } else if let Some(job) = folder_jobs.next() {
            entry.admitted = entry.admitted.saturating_add(1);
            entry.wait_ids.push(job.job_id.clone());
        }
    }

    summaries
}

/// Narrow service port for CLI uploads so tests run with stand-ins.
pub trait UploadContext: Send + Sync {
    /// Resolves the target drive folder live (CLI-R9).
    fn resolve_folder<'a>(
        &'a self,
        call: &'a Call<'a>,
        folder: &'a str,
    ) -> BoxFuture<'a, Result<Option<EntryId>, ResolveError>>;

    /// Reads the target folder live with every page (CLI-R14).
    fn list_folder_strict<'a>(
        &'a self,
        call: &'a Call<'a>,
        folder: Option<&'a EntryId>,
    ) -> BoxFuture<'a, Result<Vec<DriveEntry>, DomainError>>;

    /// Protected app directories that local upload paths must never enter.
    fn protected_roots(&self) -> &[PathBuf];

    /// Scans, issues exclusive grants, spawns folder counts and enqueues the
    /// upload plan. Returns one summary per planned path in plan order (F13).
    fn enqueue<'a>(
        &'a self,
        call: &'a Call<'a>,
        request_id: String,
        target: Option<EntryId>,
        plan: Vec<PlannedUpload>,
    ) -> BoxFuture<'a, Result<Vec<EnqueuedPath>, DomainError>>;

    /// Context passed to `super::wait::for_transfers` when waiting for completion.
    fn transfers(&self) -> Option<&dyn TransfersContext>;
}

/// Production `AppState` adapter for CLI uploads.
pub struct AppUpload {
    drive: Arc<DriveService>,
    search: Arc<SearchService>,
    transfer: Arc<TransferService>,
    upload_sources: Arc<NativeSources>,
    tasks: TaskRegistry,
    transfers: Arc<AppTransfers>,
    protected_roots: Vec<PathBuf>,
}

impl AppUpload {
    // reuse-ignore: builds the upload area adapter from AppState Arcs once at pipe start
    pub fn from_state(state: &AppState) -> Self {
        let mut protected_roots = Vec::new();
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            protected_roots.push(dir.to_path_buf());
        }
        // F5: also protect the app's data folder (database, logs, model files).
        if let Some(data_dir) = &state.data_dir {
            protected_roots.push(data_dir.clone());
        }
        Self {
            drive: Arc::clone(&state.drive),
            search: Arc::clone(&state.search),
            transfer: Arc::clone(&state.transfer),
            upload_sources: Arc::clone(&state.upload_sources),
            tasks: state.tasks.clone(),
            transfers: Arc::new(AppTransfers::from_state(state)),
            protected_roots,
        }
    }

    // reuse-ignore: CLI control handler/adapter for spawn_folder_counts; distinct from spawn_folder_counts
    fn spawn_folder_counts(
        &self,
        session: &str,
        account_scope: &str,
        candidates: &[(UploadCandidate, u32)],
    ) {
        let ids: Vec<SourceGrantId> = candidates
            .iter()
            .map(|(candidate, _)| candidate.source_grant_id.clone())
            .collect();
        let scope = self.tasks.account_scope(account_scope);
        for (grant_id, deferred) in self.upload_sources.deferred_of(session, &ids) {
            let transfer = Arc::clone(&self.transfer);
            let root = deferred.root.clone();
            let count = Arc::clone(&deferred.count);
            self.tasks
                .spawn("upload-folder-count", scope.clone(), async move {
                    crate::platform::upload_fs::count_deferred(
                        root,
                        count,
                        Arc::new(move |files, bytes, done| {
                            transfer.folder_scan_progress(grant_id.clone(), files, bytes, done);
                        }),
                    )
                    .await;
                });
        }
    }
}

impl UploadContext for AppUpload {
    // reuse-ignore: delegates directly to common::resolve_folder_id for UploadContext
    fn resolve_folder<'a>(
        &'a self,
        call: &'a Call<'a>,
        folder: &'a str,
    ) -> BoxFuture<'a, Result<Option<EntryId>, ResolveError>> {
        super::common::resolve_folder_id(&self.drive, &self.search, call.session_id, folder)
    }

    fn list_folder_strict<'a>(
        &'a self,
        call: &'a Call<'a>,
        folder: Option<&'a EntryId>,
    ) -> BoxFuture<'a, Result<Vec<DriveEntry>, DomainError>> {
        let drive = Arc::clone(&self.drive);
        let session_id = call.session_id.to_owned();
        let folder = folder.cloned();
        Box::pin(async move { drive.list_folder_strict(&session_id, folder.as_ref()).await })
    }

    fn protected_roots(&self) -> &[PathBuf] {
        &self.protected_roots
    }

    // reuse-ignore: CLI control handler/adapter for enqueue; distinct from cli_upload
    fn enqueue<'a>(
        &'a self,
        call: &'a Call<'a>,
        request_id: String,
        target: Option<EntryId>,
        plan: Vec<PlannedUpload>,
    ) -> BoxFuture<'a, Result<Vec<EnqueuedPath>, DomainError>> {
        let session_id = call.session_id.to_owned();
        let account_scope = call.account_scope.to_owned();
        Box::pin(async move {
            let paths: Vec<PathBuf> = plan.iter().map(|item| item.path.clone()).collect();
            let mut selections = scan_dropped_paths(paths).await?;
            for (selection, planned) in selections.iter_mut().zip(plan.iter()) {
                if selection.display_name() != planned.target_name {
                    selection.rename_target(planned.target_name.clone());
                }
            }
            let epoch = self
                .transfer
                .require_upload(&session_id, UPLOAD_ENQUEUE_OPERATION)?;
            let issued = self.transfer.with_upload_session(&session_id, epoch, || {
                self.upload_sources
                    .issue_fresh_batch(&session_id, selections)
            })?;
            self.spawn_folder_counts(&session_id, &account_scope, &issued);
            let grants: Vec<SourceGrantId> = issued
                .iter()
                .map(|(candidate, _)| candidate.source_grant_id.clone())
                .collect();
            let outcome = self
                .transfer
                .enqueue_upload_with_folders(
                    &session_id,
                    UploadInput {
                        request_id,
                        grants: grants.clone(),
                        target,
                    },
                )
                .await;
            match outcome {
                Ok(outcome) => Ok(summarize_enqueue_outcome(&grants, &outcome)),
                Err(error) => {
                    self.upload_sources.consume(&session_id, &grants);
                    Err(error)
                }
            }
        })
    }

    fn transfers(&self) -> Option<&dyn TransfersContext> {
        Some(self.transfers.as_ref())
    }
}

/// Dispatches `ControlRequest::Upload`; any other variant answers `UnknownRequest`.
// reuse-ignore: CLI control handler/adapter for run; distinct from run_star
pub async fn run(
    ctx: &dyn UploadContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let ControlRequest::Upload {
        write,
        local_paths,
        folder,
        on_conflict,
        wait,
    } = request
    else {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        );
    };

    let validated = match validate_local_paths(local_paths, ctx.protected_roots()) {
        Ok(paths) => paths,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };

    let target = match ctx.resolve_folder(call, folder).await {
        Ok(folder_id) => folder_id,
        Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
    };

    // CLI-R14: read the target folder live; if that read fails, queue nothing.
    let existing_entries = match ctx.list_folder_strict(call, target.as_ref()).await {
        Ok(entries) => entries,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let existing_names: Vec<String> = existing_entries
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    let local_names: Vec<String> = validated.iter().map(|(_, name)| name.clone()).collect();

    let plan = match resolve_conflicts(&local_names, &existing_names, *on_conflict) {
        Ok(plan) => plan,
        Err(conflicts) => {
            let mut error = fixed_error(ControlErrorCode::NameConflict);
            error.details = conflicts;
            return (ControlOutcome::Error(error), 0);
        }
    };

    let mut skip_rows = Vec::new();
    let mut upload_rows = Vec::new();
    let mut to_upload = Vec::new();
    for decision in &plan.decisions {
        match decision {
            ConflictDecision::Skip { index, name } => {
                // F4: skipping by `--on-conflict skip` is what the user asked for (not a failure).
                skip_rows.push(ControlRow::Item(ItemRow {
                    item: name.clone(),
                    code: None,
                    message: Some("Skipped because the name is already taken.".to_owned()),
                }));
                let _ = index;
            }
            ConflictDecision::Upload { index, name } => {
                let (path, original) = &validated[*index];
                let message = if write.dry_run {
                    if name == original {
                        "Would upload.".to_owned()
                    } else {
                        format!("Would upload as {name}.")
                    }
                } else if name == original {
                    "Queued for upload.".to_owned()
                } else {
                    format!("Queued for upload as {name}.")
                };
                upload_rows.push((
                    original.clone(),
                    ControlRow::Item(ItemRow {
                        item: original.clone(),
                        code: None,
                        message: Some(message),
                    }),
                ));
                to_upload.push(PlannedUpload {
                    path: path.clone(),
                    target_name: name.clone(),
                });
            }
        }
    }

    if write.dry_run || to_upload.is_empty() {
        let mut rows = skip_rows;
        rows.extend(upload_rows.into_iter().map(|(_, row)| row));
        let sent = emit_rows_in_chunks(rows, sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: sent,
                dry_run: write.dry_run,
            }),
            sent,
        );
    }

    let enqueued = match ctx
        .enqueue(call, write.request_id.clone(), target, to_upload)
        .await
    {
        Ok(enqueued) => enqueued,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };

    // F13: report per planned path from its grant-matched summary.
    let mut rows = skip_rows;
    let mut transfer_ids = Vec::new();
    let mut refused_count = 0usize;
    let mut admitted_count = 0usize;
    let mut first_refusal: Option<ControlError> = None;

    for ((original, queued_row), summary) in upload_rows.into_iter().zip(enqueued) {
        if summary.refused == 0 {
            admitted_count += 1;
            transfer_ids.extend(summary.wait_ids);
            rows.push(queued_row);
        } else if summary.admitted == 0 {
            refused_count += 1;
            let error = admission_item_error(summary.first_error_code.as_deref());
            if first_refusal.is_none() {
                first_refusal = Some(error.clone());
            }
            rows.push(ControlRow::Item(super::common::failed_item(
                original, &error,
            )));
        } else {
            admitted_count += 1;
            refused_count += 1;
            transfer_ids.extend(summary.wait_ids);
            let error = admission_item_error(summary.first_error_code.as_deref());
            if first_refusal.is_none() {
                first_refusal = Some(error.clone());
            }
            let noun = if summary.refused == 1 {
                "file"
            } else {
                "files"
            };
            let message = match summary.first_error_code.as_deref() {
                Some(raw) => format!("Queued with {} {noun} refused ({raw}).", summary.refused),
                None => format!("Queued with {} {noun} refused.", summary.refused),
            };
            rows.push(ControlRow::Item(ItemRow {
                item: original,
                code: Some(error.code),
                message: Some(message),
            }));
        }
    }

    // F4: emit skipped, queued and refused rows also with --wait/--follow before waiting.
    let emitted_rows = emit_rows_in_chunks(rows, sink).await;

    if refused_count > 0 && admitted_count == 0 {
        let error = first_refusal.unwrap_or_else(|| fixed_error(ControlErrorCode::Failed));
        return (ControlOutcome::Error(error), emitted_rows);
    }

    if matches!(wait, ControlWait::Queued) || transfer_ids.is_empty() {
        if refused_count > 0 {
            return (
                ControlOutcome::Error(fixed_error(ControlErrorCode::PartFailed)),
                emitted_rows,
            );
        }
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted_rows,
                dry_run: false,
            }),
            emitted_rows,
        );
    }

    let Some(transfers_ctx) = ctx.transfers() else {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Failed)),
            emitted_rows,
        );
    };
    let (wait_outcome, wait_rows) =
        super::wait::for_transfers(transfers_ctx, call, &transfer_ids, *wait, sink).await;
    if refused_count > 0 && matches!(wait_outcome, ControlOutcome::Data(_)) {
        (
            ControlOutcome::Error(fixed_error(ControlErrorCode::PartFailed)),
            emitted_rows + wait_rows,
        )
    } else {
        (wait_outcome, emitted_rows + wait_rows)
    }
}

fn admission_item_error(error_code: Option<&str>) -> ControlError {
    let code = super::common::transfer_error_code(error_code);
    let mut error = fixed_error(code);
    if let Some(raw) = error_code {
        error.message = format!("Upload refused ({raw}).");
    }
    error
}

/// Validates every local path before anything is scanned or queued.
/// Rejects relative paths, missing paths, symlinks/reparse links that lead out,
/// and paths inside the app's own folders.
// reuse-ignore: CLI control handler/adapter for validate_local_paths; distinct from fixed_message
fn validate_local_paths(
    raw_paths: &[String],
    protected_roots: &[PathBuf],
) -> Result<Vec<(PathBuf, String)>, ControlError> {
    if raw_paths.is_empty() {
        return Err(ControlError::new(
            ControlErrorCode::Usage,
            "At least one local path is required.",
            "Pass one or more absolute file or folder paths.",
        ));
    }
    if raw_paths.len() > MAX_CLI_UPLOAD_PATHS {
        return Err(ControlError::new(
            ControlErrorCode::Usage,
            format!("Too many local paths (limit {MAX_CLI_UPLOAD_PATHS})."),
            "Split the upload into smaller batches.",
        ));
    }

    let canonical_protected: Vec<PathBuf> = protected_roots
        .iter()
        .filter_map(|root| fs::canonicalize(root).ok())
        .collect();

    let mut validated = Vec::with_capacity(raw_paths.len());
    for raw in raw_paths {
        if raw.is_empty() || raw.chars().any(char::is_control) {
            return Err(ControlError::new(
                ControlErrorCode::Usage,
                "Invalid local path.",
                "Pass a valid absolute file or folder path.",
            ));
        }
        let path = PathBuf::from(raw);
        if !path.is_absolute() {
            return Err(ControlError::new(
                ControlErrorCode::Usage,
                "Local paths must be absolute.",
                "Pass an absolute path to the file or folder.",
            ));
        }
        let meta = fs::symlink_metadata(&path).map_err(|_| {
            ControlError::new(
                ControlErrorCode::NotFound,
                "A local path does not exist or cannot be read.",
                "Check that the file or folder exists and try again.",
            )
        })?;
        if is_link_or_reparse(&meta) {
            return Err(ControlError::new(
                ControlErrorCode::Usage,
                "Links that redirect outside are not allowed.",
                "Pass the real file or folder path instead.",
            ));
        }
        let canonical = fs::canonicalize(&path).map_err(|_| {
            ControlError::new(
                ControlErrorCode::NotFound,
                "A local path does not exist or cannot be read.",
                "Check that the file or folder exists and try again.",
            )
        })?;
        // F5: refuse paths inside or containing the app's own folders.
        if canonical_protected
            .iter()
            .any(|root| canonical.starts_with(root) || root.starts_with(&canonical))
        {
            return Err(ControlError::new(
                ControlErrorCode::Usage,
                "Paths inside or containing the app directory cannot be uploaded.",
                "Choose a file or folder outside MyPikPak.",
            ));
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                ControlError::new(
                    ControlErrorCode::Usage,
                    "A local path has no valid file or folder name.",
                    "Choose a file or folder rather than a drive root.",
                )
            })?
            .to_owned();
        validated.push((path, name));
    }
    Ok(validated)
}

#[cfg(windows)]
fn is_link_or_reparse(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
fn is_link_or_reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiring::control::{AnswerStore, ControlGauge, read::NoopSink};
    use mypikpak_core::{
        tasks::TaskScope,
        transfers::{
            ControlAction, Destination, EnqueueOutcome, FolderControlAction, TransferEvent,
            TransferSnapshot, TransferTaskView, UploadFolderJobView, UploadFolderJobViewState,
            UploadFolderTotalView, UploadFoldersView, UploadPaceView,
        },
    };
    use mypikpak_domain::{
        control::{ControlWrite, OnConflict},
        drive::{EntryCategory, EntryKind},
        transfers::{
            OperationId, TransferId, TransferState, UploadAdmission, UploadAdmissionItem,
            UploadCandidateKind, UploadId,
        },
    };
    use std::{
        path::Path,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    };
    use tokio::sync::mpsc;

    struct StandInUpload {
        entries: Result<Vec<DriveEntry>, DomainError>,
        queued: Mutex<Vec<Vec<PlannedUpload>>>,
        enqueue_calls: AtomicUsize,
        outcome_override: Mutex<Option<UploadEnqueueOutcome>>,
        transfers: Option<Arc<dyn TransfersContext>>,
    }

    impl StandInUpload {
        fn with_entries(entries: Vec<DriveEntry>) -> Self {
            Self {
                entries: Ok(entries),
                queued: Mutex::new(Vec::new()),
                enqueue_calls: AtomicUsize::new(0),
                outcome_override: Mutex::new(None),
                transfers: None,
            }
        }
    }

    fn candidate(grant: &str, name: &str, kind: UploadCandidateKind) -> UploadCandidate {
        UploadCandidate {
            source_grant_id: SourceGrantId(grant.to_owned()),
            kind,
            display_name: name.to_owned(),
            relative_dir: String::new(),
            file_count: u32::from(kind == UploadCandidateKind::File),
            total_bytes: 4,
        }
    }

    impl UploadContext for StandInUpload {
        fn resolve_folder<'a>(
            &'a self,
            _call: &'a Call<'a>,
            _folder: &'a str,
        ) -> BoxFuture<'a, Result<Option<EntryId>, ResolveError>> {
            Box::pin(async { Ok(Some(EntryId("folder-1".into()))) })
        }

        fn list_folder_strict<'a>(
            &'a self,
            _call: &'a Call<'a>,
            _folder: Option<&'a EntryId>,
        ) -> BoxFuture<'a, Result<Vec<DriveEntry>, DomainError>> {
            let res = self.entries.clone();
            Box::pin(async move { res })
        }

        fn protected_roots(&self) -> &[PathBuf] {
            &[]
        }

        fn enqueue<'a>(
            &'a self,
            _call: &'a Call<'a>,
            request_id: String,
            _target: Option<EntryId>,
            plan: Vec<PlannedUpload>,
        ) -> BoxFuture<'a, Result<Vec<EnqueuedPath>, DomainError>> {
            self.enqueue_calls.fetch_add(1, Ordering::AcqRel);
            let grants: Vec<SourceGrantId> = (0..plan.len())
                .map(|i| SourceGrantId(format!("g-{i}")))
                .collect();
            let outcome = if let Some(outcome) = self.outcome_override.lock().unwrap().take() {
                outcome
            } else {
                let items = plan
                    .iter()
                    .enumerate()
                    .map(|(i, item)| UploadAdmissionItem {
                        candidate: candidate(
                            &format!("g-{i}"),
                            &item.target_name,
                            UploadCandidateKind::File,
                        ),
                        upload_id: Some(UploadId(format!("tr-{i}"))),
                        error_code: None,
                        empty_directory: false,
                    })
                    .collect();
                UploadEnqueueOutcome {
                    admission: UploadAdmission {
                        request_id,
                        items,
                        expanded_file_count: plan.len() as u32,
                        empty_directory_count: 0,
                    },
                    folders: Vec::new(),
                }
            };
            self.queued.lock().unwrap().push(plan);
            let summarized = summarize_enqueue_outcome(&grants, &outcome);
            Box::pin(async move { Ok(summarized) })
        }

        fn transfers(&self) -> Option<&dyn TransfersContext> {
            self.transfers.as_deref()
        }
    }

    fn remote_file(name: &str) -> DriveEntry {
        DriveEntry {
            width: None,
            height: None,
            id: EntryId(format!("id-{name}")),
            name: name.to_owned(),
            kind: EntryKind::File,
            category: EntryCategory::Video,
            size_bytes: Some(10),
            content_hash: None,
            modified_at: None,
            created_at: None,
            starred: false,
        }
    }

    fn make_file(dir: &Path, name: &str) -> String {
        let path = dir.join(name);
        fs::write(&path, b"data").unwrap();
        path.to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn cli_r14_a_taken_name_queues_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let first = make_file(dir.path(), "taken.mkv");
        let second = make_file(dir.path(), "fresh.mkv");
        let ctx = StandInUpload::with_entries(vec![remote_file("TAKEN.mkv")]);
        let call = Call {
            session_id: "s-1",
            account_scope: "acct-1",
        };
        let request = ControlRequest::Upload {
            write: ControlWrite {
                request_id: "req-1".into(),
                dry_run: false,
            },
            local_paths: vec![first, second],
            folder: "/Uploads".into(),
            on_conflict: OnConflict::Fail,
            wait: ControlWait::Queued,
        };
        let mut sink = NoopSink;
        let (outcome, _) = run(&ctx, &call, &request, &mut sink).await;
        match outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::NameConflict);
                assert_eq!(error.details, vec!["taken.mkv".to_owned()]);
            }
            ControlOutcome::Data(_) => panic!("expected name_conflict"),
        }
        assert_eq!(ctx.enqueue_calls.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn cli_r14_an_unreadable_target_queues_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = make_file(dir.path(), "video.mkv");
        let ctx = StandInUpload {
            entries: Err(DomainError::NetworkFailed),
            queued: Mutex::new(Vec::new()),
            enqueue_calls: AtomicUsize::new(0),
            outcome_override: Mutex::new(None),
            transfers: None,
        };
        let call = Call {
            session_id: "s-1",
            account_scope: "acct-1",
        };
        let request = ControlRequest::Upload {
            write: ControlWrite {
                request_id: "req-2".into(),
                dry_run: false,
            },
            local_paths: vec![path],
            folder: "/Uploads".into(),
            on_conflict: OnConflict::KeepBoth,
            wait: ControlWait::Queued,
        };
        let mut sink = NoopSink;
        let (outcome, _) = run(&ctx, &call, &request, &mut sink).await;
        match outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::NetworkFailed);
            }
            ControlOutcome::Data(_) => panic!("expected network_failed"),
        }
        assert_eq!(ctx.enqueue_calls.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn cli_r12_an_upload_sent_twice_is_queued_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = make_file(dir.path(), "once.mkv");
        let ctx = Arc::new(StandInUpload::with_entries(Vec::new()));
        let store = AnswerStore::with_limits(std::time::Duration::from_secs(60), 16);
        let registry = TaskRegistry::new();
        let gauge = ControlGauge::new();
        let request = ControlRequest::Upload {
            write: ControlWrite {
                request_id: "req-once".into(),
                dry_run: false,
            },
            local_paths: vec![path],
            folder: "/Uploads".into(),
            on_conflict: OnConflict::Fail,
            wait: ControlWait::Queued,
        };

        let ctx_a = Arc::clone(&ctx);
        let req_a = request.clone();
        let mut sink_a = NoopSink;
        let first = store
            .execute_write(
                Some("acct-1".into()),
                "req-once".into(),
                req_a.clone(),
                &registry,
                TaskScope::named("test.upload.once"),
                &gauge,
                &mut sink_a,
                move |mut sink| async move {
                    let call = Call {
                        session_id: "s-1",
                        account_scope: "acct-1",
                    };
                    let (outcome, _) = run(ctx_a.as_ref(), &call, &req_a, &mut sink).await;
                    mypikpak_domain::control::ControlReply {
                        account: Some("acct-1".into()),
                        outcome,
                    }
                },
            )
            .await;

        let ctx_b = Arc::clone(&ctx);
        let req_b = request.clone();
        let mut sink_b = NoopSink;
        let second = store
            .execute_write(
                Some("acct-1".into()),
                "req-once".into(),
                req_b.clone(),
                &registry,
                TaskScope::named("test.upload.once"),
                &gauge,
                &mut sink_b,
                move |mut sink| async move {
                    let call = Call {
                        session_id: "s-1",
                        account_scope: "acct-1",
                    };
                    let (outcome, _) = run(ctx_b.as_ref(), &call, &req_b, &mut sink).await;
                    mypikpak_domain::control::ControlReply {
                        account: Some("acct-1".into()),
                        outcome,
                    }
                },
            )
            .await;

        assert_eq!(first, second);
        assert_eq!(ctx.enqueue_calls.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn cli_r14_dry_run_queues_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = make_file(dir.path(), "preview.mkv");
        let ctx = StandInUpload::with_entries(vec![remote_file("preview.mkv")]);
        let call = Call {
            session_id: "s-1",
            account_scope: "acct-1",
        };
        let request = ControlRequest::Upload {
            write: ControlWrite {
                request_id: "req-dry".into(),
                dry_run: true,
            },
            local_paths: vec![path],
            folder: "/Uploads".into(),
            on_conflict: OnConflict::KeepBoth,
            wait: ControlWait::Queued,
        };
        let mut sink = NoopSink;
        let (outcome, items) = run(&ctx, &call, &request, &mut sink).await;
        assert_eq!(
            outcome,
            ControlOutcome::Data(ControlData::Written {
                rows: 1,
                dry_run: true,
            })
        );
        assert_eq!(items, 1);
        assert_eq!(ctx.enqueue_calls.load(Ordering::Acquire), 0);
    }

    #[test]
    fn cli_upload_refuses_relative_missing_and_protected_paths() {
        let dir = tempfile::tempdir().unwrap();
        let protected = dir.path().join("app");
        fs::create_dir_all(&protected).unwrap();
        let inside = make_file(&protected, "secret.db");
        assert!(validate_local_paths(&["relative.txt".into()], &[]).is_err());
        assert!(
            validate_local_paths(
                &[dir.path().join("missing.txt").to_string_lossy().into()],
                &[]
            )
            .is_err()
        );
        assert!(validate_local_paths(&[inside], &[protected]).is_err());
        let too_many: Vec<String> = (0..=MAX_CLI_UPLOAD_PATHS)
            .map(|i| format!("C:\\x\\{i}.txt"))
            .collect();
        let err = validate_local_paths(&too_many, &[]).unwrap_err();
        assert_eq!(err.code, ControlErrorCode::Usage);
        assert!(err.message.contains("1000"));
    }

    #[tokio::test]
    async fn cli_upload_a_refused_item_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let good = make_file(dir.path(), "good.mkv");
        let bad = make_file(dir.path(), "bad.mkv");
        let ctx = StandInUpload::with_entries(Vec::new());
        *ctx.outcome_override.lock().unwrap() = Some(UploadEnqueueOutcome {
            admission: UploadAdmission {
                request_id: "req-refused".into(),
                items: vec![
                    UploadAdmissionItem {
                        candidate: candidate("g-0", "good.mkv", UploadCandidateKind::File),
                        upload_id: Some(UploadId("tr-0".into())),
                        error_code: None,
                        empty_directory: false,
                    },
                    UploadAdmissionItem {
                        candidate: candidate("g-1", "bad.mkv", UploadCandidateKind::File),
                        upload_id: None,
                        error_code: Some("traffic_quota_reached".into()),
                        empty_directory: false,
                    },
                ],
                expanded_file_count: 1,
                empty_directory_count: 0,
            },
            folders: Vec::new(),
        });
        let call = Call {
            session_id: "s-1",
            account_scope: "acct-1",
        };
        let request = ControlRequest::Upload {
            write: ControlWrite {
                request_id: "req-refused".into(),
                dry_run: false,
            },
            local_paths: vec![good, bad],
            folder: "/Uploads".into(),
            on_conflict: OnConflict::Fail,
            wait: ControlWait::Queued,
        };
        let mut sink = super::super::common::CollectingSink::new();
        let (outcome, _) = run(&ctx, &call, &request, &mut sink).await;
        match outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::PartFailed);
            }
            ControlOutcome::Data(_) => panic!("expected part_failed"),
        }
        let refused = sink
            .rows
            .iter()
            .find_map(|row| match row {
                ControlRow::Item(item) if item.item == "bad.mkv" => Some(item),
                _ => None,
            })
            .expect("refused item row");
        assert_eq!(refused.code, Some(ControlErrorCode::QuotaReached));
    }

    #[tokio::test]
    async fn cli_upload_a_skipped_name_is_no_failure() {
        let dir = tempfile::tempdir().unwrap();
        let taken = make_file(dir.path(), "taken.mkv");
        let fresh = make_file(dir.path(), "fresh.mkv");
        let ctx = StandInUpload::with_entries(vec![remote_file("taken.mkv")]);
        let call = Call {
            session_id: "s-1",
            account_scope: "acct-1",
        };
        let request = ControlRequest::Upload {
            write: ControlWrite {
                request_id: "req-skip".into(),
                dry_run: false,
            },
            local_paths: vec![taken, fresh],
            folder: "/Uploads".into(),
            on_conflict: OnConflict::Skip,
            wait: ControlWait::Queued,
        };
        let mut sink = super::super::common::CollectingSink::new();
        let (outcome, _) = run(&ctx, &call, &request, &mut sink).await;
        assert_eq!(
            outcome,
            ControlOutcome::Data(ControlData::Written {
                rows: 2,
                dry_run: false,
            })
        );
        let skipped = sink
            .rows
            .iter()
            .find_map(|row| match row {
                ControlRow::Item(item) if item.item == "taken.mkv" => Some(item),
                _ => None,
            })
            .expect("skipped item row");
        assert_eq!(skipped.code, None);
    }

    #[test]
    fn cli_upload_refuses_the_folders_of_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let exe_dir = dir.path().join("bin");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&exe_dir).unwrap();
        let db_file = make_file(&data_dir, "mypikpak.db");
        let exe_file = make_file(&exe_dir, "mypikpak.exe");
        let protected = vec![exe_dir, data_dir];

        assert!(validate_local_paths(&[db_file], &protected).is_err());
        assert!(validate_local_paths(&[exe_file], &protected).is_err());
        assert!(
            validate_local_paths(&[dir.path().to_string_lossy().into_owned()], &protected).is_err()
        );
    }

    #[tokio::test]
    async fn cli_upload_a_small_folder_is_one_answer() {
        let dir = tempfile::tempdir().unwrap();
        let album = dir.path().join("album");
        fs::create_dir_all(&album).unwrap();
        let ctx = StandInUpload::with_entries(Vec::new());
        *ctx.outcome_override.lock().unwrap() = Some(UploadEnqueueOutcome {
            admission: UploadAdmission {
                request_id: "req-small-folder".into(),
                items: vec![
                    UploadAdmissionItem {
                        candidate: candidate("g-0", "1.mkv", UploadCandidateKind::File),
                        upload_id: Some(UploadId("u-1".into())),
                        error_code: None,
                        empty_directory: false,
                    },
                    UploadAdmissionItem {
                        candidate: candidate("g-0", "2.mkv", UploadCandidateKind::File),
                        upload_id: Some(UploadId("u-2".into())),
                        error_code: None,
                        empty_directory: false,
                    },
                    UploadAdmissionItem {
                        candidate: candidate("g-0", "3.mkv", UploadCandidateKind::File),
                        upload_id: None,
                        error_code: Some("upload_limit_exceeded".into()),
                        empty_directory: false,
                    },
                ],
                expanded_file_count: 3,
                empty_directory_count: 0,
            },
            folders: Vec::new(),
        });
        let call = Call {
            session_id: "s-1",
            account_scope: "acct-1",
        };
        let request = ControlRequest::Upload {
            write: ControlWrite {
                request_id: "req-small-folder".into(),
                dry_run: false,
            },
            local_paths: vec![album.to_string_lossy().into_owned()],
            folder: "/Uploads".into(),
            on_conflict: OnConflict::Fail,
            wait: ControlWait::Queued,
        };
        let mut sink = super::super::common::CollectingSink::new();
        let (outcome, emitted) = run(&ctx, &call, &request, &mut sink).await;
        assert_eq!(emitted, 1);
        match outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::PartFailed);
            }
            ControlOutcome::Data(_) => panic!("expected part_failed"),
        }
        assert_eq!(sink.rows.len(), 1);
        match &sink.rows[0] {
            ControlRow::Item(item) => {
                assert_eq!(item.item, "album");
                assert_eq!(item.code, Some(ControlErrorCode::QuotaReached));
                let msg = item.message.as_deref().unwrap_or("");
                assert!(msg.contains("1 file refused"), "{msg}");
                assert!(msg.contains("upload_limit_exceeded"), "{msg}");
            }
            other => panic!("expected item row, got {other:?}"),
        }
    }

    struct CompletedQueue {
        task_id: String,
        job_id: String,
    }

    impl TransfersContext for CompletedQueue {
        fn snapshot(
            &self,
            session_id: &str,
        ) -> BoxFuture<'_, Result<TransferSnapshot, DomainError>> {
            let session_id = session_id.to_owned();
            let task_id = self.task_id.clone();
            Box::pin(async move {
                Ok(TransferSnapshot {
                    session_id,
                    revision: 1,
                    tasks: vec![TransferTaskView {
                        transfer_id: TransferId(task_id),
                        upload: Some(Box::new(mypikpak_core::transfers::UploadTaskView {
                            operation_id: OperationId("op-solo".into()),
                            target_folder_id: Some(EntryId("folder-1".into())),
                            source_reverify_required: false,
                            hashing: false,
                        })),
                        source_entry_id: EntryId("solo".into()),
                        name: "solo.mkv".into(),
                        category: EntryCategory::Video,
                        transferred_bytes: 4,
                        total_bytes: Some(4),
                        speed_bytes_per_sec: None,
                        state: TransferState::Completed,
                        destination_label: "Uploads".into(),
                        completed_at_ms: Some(10),
                        can_delete_local_file: false,
                        error_code: None,
                    }],
                })
            })
        }

        fn upload_folders(
            &self,
            _session_id: &str,
        ) -> BoxFuture<'_, Result<UploadFoldersView, DomainError>> {
            let job_id = self.job_id.clone();
            Box::pin(async move {
                Ok(UploadFoldersView {
                    revision: 1,
                    jobs: vec![UploadFolderJobView {
                        job_id,
                        position: 0,
                        name: "big".into(),
                        target_folder_id: Some(EntryId("folder-1".into())),
                        target_label: "Uploads".into(),
                        state: UploadFolderJobViewState::Done,
                        reason: None,
                        files_total: Some(1200),
                        bytes_total: Some(4800),
                        files_done: 1200,
                        bytes_done: 4800,
                        files_failed: 0,
                        files_skipped: 0,
                        speed_bps: 0,
                        sending: false,
                        created_at_ms: 1,
                        completed_at_ms: Some(10),
                    }],
                    pace: UploadPaceView::default(),
                    total: UploadFolderTotalView::default(),
                })
            })
        }

        fn control(
            &self,
            _session_id: &str,
            _action: ControlAction,
            _ids: Vec<TransferId>,
        ) -> BoxFuture<'_, Result<mypikpak_core::transfers::ControlOutcome, DomainError>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }

        fn control_upload_folders(
            &self,
            _session_id: &str,
            _action: FolderControlAction,
            _job_ids: Vec<String>,
        ) -> BoxFuture<'_, Result<UploadFoldersView, DomainError>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }

        fn hold_restored_folders(&self, _hold: bool) {}

        fn subscribe(
            &self,
            _session_id: &str,
        ) -> BoxFuture<'_, Result<mpsc::Receiver<TransferEvent>, DomainError>> {
            let (_tx, rx) = mpsc::channel(4);
            Box::pin(async move { Ok(rx) })
        }

        fn list_folder_strict(
            &self,
            _session_id: &str,
            _folder: Option<EntryId>,
        ) -> BoxFuture<'_, Result<Vec<DriveEntry>, DomainError>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn get_entry(
            &self,
            _session_id: &str,
            _id: EntryId,
        ) -> BoxFuture<'_, Result<DriveEntry, DomainError>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }

        fn enqueue_download(
            &self,
            _session_id: &str,
            _request_id: String,
            _entry_ids: Vec<EntryId>,
            _destination: Destination,
        ) -> BoxFuture<'_, Result<EnqueueOutcome, DomainError>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }

        fn issue_destination(
            &self,
            _session_id: &str,
            _path: PathBuf,
            _label: String,
        ) -> BoxFuture<'_, Result<Destination, DomainError>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }

        fn default_download_folder(
            &self,
            _session_id: &str,
        ) -> BoxFuture<'_, Result<(PathBuf, String), DomainError>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }

        fn folder_exists(&self, _path: PathBuf) -> BoxFuture<'_, bool> {
            Box::pin(async { true })
        }

        fn monotonic_ms(&self) -> u64 {
            0
        }
    }

    #[tokio::test]
    async fn cli_upload_a_folder_job_is_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let solo = make_file(dir.path(), "solo.mkv");
        let big = dir.path().join("big");
        fs::create_dir_all(&big).unwrap();
        let mut ctx = StandInUpload::with_entries(Vec::new());
        ctx.transfers = Some(Arc::new(CompletedQueue {
            task_id: "u-solo".into(),
            job_id: "fj-big".into(),
        }));
        *ctx.outcome_override.lock().unwrap() = Some(UploadEnqueueOutcome {
            admission: UploadAdmission {
                request_id: "req-folder-job".into(),
                items: vec![
                    UploadAdmissionItem {
                        candidate: candidate("g-0", "solo.mkv", UploadCandidateKind::File),
                        upload_id: Some(UploadId("u-solo".into())),
                        error_code: None,
                        empty_directory: false,
                    },
                    UploadAdmissionItem {
                        candidate: candidate("g-1", "big", UploadCandidateKind::Directory),
                        upload_id: None,
                        error_code: None,
                        empty_directory: false,
                    },
                ],
                expanded_file_count: 1,
                empty_directory_count: 0,
            },
            folders: vec![UploadFolderJobView {
                job_id: "fj-big".into(),
                position: 0,
                name: "big".into(),
                target_folder_id: Some(EntryId("folder-1".into())),
                target_label: "Uploads".into(),
                state: UploadFolderJobViewState::Running,
                reason: None,
                files_total: Some(1200),
                bytes_total: Some(4800),
                files_done: 0,
                bytes_done: 0,
                files_failed: 0,
                files_skipped: 0,
                speed_bps: 0,
                sending: false,
                created_at_ms: 1,
                completed_at_ms: None,
            }],
        });
        let call = Call {
            session_id: "s-1",
            account_scope: "acct-1",
        };
        let request = ControlRequest::Upload {
            write: ControlWrite {
                request_id: "req-folder-job".into(),
                dry_run: false,
            },
            local_paths: vec![solo, big.to_string_lossy().into_owned()],
            folder: "/Uploads".into(),
            on_conflict: OnConflict::Fail,
            wait: ControlWait::Done,
        };
        let mut sink = super::super::common::CollectingSink::new();
        let (outcome, _) = run(&ctx, &call, &request, &mut sink).await;
        assert!(
            matches!(outcome, ControlOutcome::Data(ControlData::Written { .. })),
            "expected Written outcome, got {outcome:?}"
        );
        let waited_ids: Vec<String> = sink
            .rows
            .iter()
            .filter_map(|row| match row {
                ControlRow::Transfer(t) => Some(t.id.clone()),
                _ => None,
            })
            .collect();
        assert!(waited_ids.contains(&"u-solo".to_owned()), "{waited_ids:?}");
        assert!(waited_ids.contains(&"fj-big".to_owned()), "{waited_ids:?}");
    }
}

//! LUP-B10/B19: admission of a large drop. Path-only folder grants become
//! job rows (one per top folder); every other grant resolves exactly as
//! today. The answer carries `folders` next to `items`; a repeated request
//! id answers from `upload_folder_jobs`.

use mypikpak_domain::{
    error::DomainError,
    transfers::{
        OperationId, TransferId, TransferRequestRecord, UploadAdmission, UploadAdmissionItem,
        UploadCandidate, UploadCandidateKind, UploadFolderJobRecord, UploadFolderJobState,
        UploadId,
    },
};

use crate::transfers::{
    engine::core::EngineCommand,
    ports::{FolderAdmission, InsertOutcome, UploadFolderFailure},
    state::{MAX_FOLDER_FILES, sanitize_segment, valid_key},
    store_call::store_call,
    upload::{
        UPLOAD_ENQUEUE_OPERATION,
        ports::{FolderJobSource, UploadInput},
    },
    views::{
        FolderControlAction, UploadEnqueueOutcome, UploadFolderJobView, UploadFolderJobViewState,
        UploadFoldersView,
    },
};

impl crate::transfers::service::facade::TransferService {
    // reuse-ignore: LUP upload admission with folder jobs; parallels enqueue_download for the other direction (shared admission vocabulary only)
    pub async fn enqueue_upload_with_folders(
        &self,
        expected: &str,
        input: UploadInput,
    ) -> Result<UploadEnqueueOutcome, DomainError> {
        if !valid_key(&input.request_id)
            || input.request_id.len() > 128
            || input.grants.is_empty()
            || input.grants.len()
                > MAX_FOLDER_FILES + mypikpak_domain::limits::UPLOAD_JOB_MAX_FOLDERS
            || input
                .grants
                .iter()
                .any(|id| id.0.len() > 128 || !valid_key(&id.0))
            || input
                .target
                .as_ref()
                .is_some_and(|id| id.0.len() > 1024 || !valid_key(&id.0))
        {
            return Err(DomainError::InvalidInput);
        }
        let _admission = self.admission.lock().await;
        let epoch = self.require_upload(expected, UPLOAD_ENQUEUE_OPERATION)?;
        let upload = self
            .upload
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let store = self.store()?;
        let account = self
            .session
            .with_committed_account(expected, Some(epoch), |_, scope| Ok(scope.clone()))?;
        let mut grants = input.grants;
        let mut seen = std::collections::HashSet::new();
        grants.retain(|id| seen.insert(id.clone()));
        let mut sorted: Vec<_> = grants.iter().map(|id| id.0.as_str()).collect();
        sorted.sort_unstable();
        let canonical = serde_json::to_vec(&(input.target.as_ref().map(|id| &id.0), sorted))
            .map_err(|_| DomainError::InvalidInput)?;
        let digest = canonical.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
        let digest = format!("upload:{digest:016x}");
        let request = input.request_id;
        let replay = store_call(&store, {
            let (account, request) = (account.clone(), request.clone());
            move |store| store.find_request(&account, &request)
        })
        .await?;
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        if let Some(existing) = replay {
            if existing.request_digest != digest {
                return Err(DomainError::RequestConflict);
            }
            return self
                .replay_upload_outcome(&store, &account, &request, expected, epoch)
                .await;
        }
        self.snapshot(expected).await?;
        let label =
            super::super::admission::target_label(&upload.drive, expected, input.target.as_ref())
                .await?;
        // LUP-B10: which grants are path-only folders of a large drop?
        // F3: a bad grant rejects its own item only.
        let mut job_sources: Vec<(mypikpak_domain::transfers::SourceGrantId, FolderJobSource)> =
            Vec::new();
        let mut normal_grants = Vec::new();
        let mut rejected_grants = Vec::new();
        for grant in &grants {
            match upload.source.folder_job_source(expected, grant) {
                Ok(Some(source)) => job_sources.push((grant.clone(), source)),
                Ok(None) => normal_grants.push(grant.clone()),
                Err(error) => rejected_grants.push((grant.clone(), error)),
            }
        }
        let target_parent = match (input.target.as_ref(), job_sources.is_empty()) {
            (Some(target), false) => upload
                .drive
                .get_entry(expected, target)
                .await?
                .location_path
                .last()
                .and_then(|ancestor| ancestor.id.clone()),
            _ => None,
        };
        let now = self.clock.unix_ms();
        let mut admission = UploadAdmission {
            request_id: request.clone(),
            items: Vec::new(),
            expanded_file_count: 0,
            empty_directory_count: 0,
        };
        for (grant, error) in rejected_grants {
            admission.items.push(super::super::admission::rejected(
                UploadCandidate {
                    source_grant_id: grant,
                    kind: UploadCandidateKind::File,
                    display_name: "未授权的来源".into(),
                    relative_dir: String::new(),
                    file_count: 0,
                    total_bytes: 0,
                },
                error,
            ));
        }
        let mut tasks = Vec::new();
        let mut expanded = 0_usize;
        for grant in &normal_grants {
            let (candidate, files, empty) = match upload.source.resolve(expected, grant) {
                Ok(source) => source,
                Err(error) => {
                    admission.items.push(super::super::admission::rejected(
                        UploadCandidate {
                            source_grant_id: grant.clone(),
                            kind: UploadCandidateKind::File,
                            display_name: "未授权的来源".into(),
                            relative_dir: String::new(),
                            file_count: 0,
                            total_bytes: 0,
                        },
                        error,
                    ));
                    continue;
                }
            };
            admission.expanded_file_count = admission
                .expanded_file_count
                .saturating_add(candidate.file_count);
            admission.empty_directory_count = admission.empty_directory_count.saturating_add(empty);
            if expanded + files.len() > MAX_FOLDER_FILES {
                admission.items.push(super::super::admission::rejected(
                    candidate,
                    DomainError::UploadLimitExceeded,
                ));
                continue;
            }
            expanded += files.len();
            if files.is_empty() {
                admission.items.push(UploadAdmissionItem {
                    candidate,
                    upload_id: None,
                    error_code: None,
                    empty_directory: true,
                });
                continue;
            }
            for (index, file) in files.into_iter().enumerate() {
                let item = UploadCandidate {
                    kind: UploadCandidateKind::File,
                    display_name: file.name.clone(),
                    relative_dir: file.relative_dir.clone(),
                    file_count: 1,
                    total_bytes: file.fingerprint.size_bytes,
                    source_grant_id: grant.clone(),
                };
                if file.fingerprint.size_bytes > crate::limits::MAX_SOURCE_BYTES {
                    admission.items.push(super::super::admission::rejected(
                        item,
                        DomainError::UploadLimitExceeded,
                    ));
                    continue;
                }
                if sanitize_segment(&file.name).as_deref() != Some(file.name.as_str())
                    || !super::super::admission::valid_relative(&file.relative_dir)
                {
                    admission.items.push(super::super::admission::rejected(
                        item,
                        DomainError::InvalidInput,
                    ));
                    continue;
                }
                let key = format!("{}:{index}", grant.0);
                let token =
                    crate::shared::ids::random_tag(&now.to_le_bytes(), &[expected, &request, &key]);
                let id = TransferId(format!("u-{token}"));
                tasks.push(super::feeder::queued_upload_record(
                    id.clone(),
                    account.clone(),
                    request.clone(),
                    key,
                    grant.clone(),
                    file.path,
                    file.fingerprint,
                    input.target.clone(),
                    label.clone(),
                    file.relative_dir,
                    file.name,
                    OperationId(format!("upload-{token}")),
                    now,
                ));
                admission.items.push(UploadAdmissionItem {
                    candidate: item,
                    upload_id: Some(UploadId(id.0)),
                    error_code: None,
                    empty_directory: false,
                });
            }
        }
        // One job per top folder; the count decides counting vs running.
        let mut jobs: Vec<UploadFolderJobRecord> = Vec::new();
        let mut job_grants: std::collections::HashMap<String, Option<String>> =
            std::collections::HashMap::new();
        // Accepted job items are answered in `folders`, never written to
        // upload_request_items (their rows live in upload_folder_jobs).
        let mut job_items: Vec<UploadAdmissionItem> = Vec::new();
        let mut job_expanded = 0_u32;
        for (position, (grant, source)) in job_sources.into_iter().enumerate() {
            let candidate = UploadCandidate {
                source_grant_id: grant.clone(),
                kind: UploadCandidateKind::Directory,
                display_name: source.name.clone(),
                relative_dir: String::new(),
                file_count: 0,
                total_bytes: 0,
            };
            if position >= mypikpak_domain::limits::UPLOAD_JOB_MAX_FOLDERS {
                admission.items.push(super::super::admission::rejected(
                    candidate,
                    DomainError::UploadLimitExceeded,
                ));
                continue;
            }
            let progress = upload.source.folder_scan_progress(expected, &grant);
            if let Some((files, _, true)) = progress
                && files > mypikpak_domain::limits::UPLOAD_JOB_MAX_FILES as u64
            {
                admission.items.push(super::super::admission::rejected(
                    candidate,
                    DomainError::UploadLimitExceeded,
                ));
                continue;
            }
            let (state, files_total, bytes_total) = match progress {
                Some((files, bytes, true)) => {
                    (UploadFolderJobState::Running, Some(files), Some(bytes))
                }
                _ => (UploadFolderJobState::Counting, None, None),
            };
            let token =
                crate::shared::ids::random_tag(&now.to_le_bytes(), &[expected, &request, &grant.0]);
            let job = UploadFolderJobRecord {
                job_id: format!("fj-{token}"),
                account: account.clone(),
                request_id: request.clone(),
                position: position as u32,
                source_root: source.root,
                display_name: source.name.clone(),
                target: input.target.clone(),
                target_parent: target_parent.clone(),
                target_label: label.clone(),
                state,
                reason: None,
                cursor: None,
                files_total,
                bytes_total,
                files_done: 0,
                bytes_done: 0,
                files_skipped: 0,
                resent: false,
                created_at: now,
                updated_at: now,
                completed_at: None,
            };
            let mut item = UploadAdmissionItem {
                candidate,
                upload_id: None,
                error_code: None,
                empty_directory: false,
            };
            item.candidate.file_count = files_total.unwrap_or(0) as u32;
            item.candidate.total_bytes = bytes_total.unwrap_or(0);
            job_expanded = job_expanded.saturating_add(item.candidate.file_count);
            job_items.push(item);
            job_grants.insert(
                job.job_id.clone(),
                match state {
                    UploadFolderJobState::Counting => Some(grant.0.clone()),
                    _ => None,
                },
            );
            jobs.push(job);
        }
        let header = TransferRequestRecord {
            account_scope: account.clone(),
            request_id: request.clone(),
            request_digest: digest,
            created_at_ms: now,
            items: Vec::new(),
        };
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        let scan_ms = upload.source.scan_ms(expected, &grants);
        let admitted_files = tasks.len();
        let admitted_bytes: u64 = tasks.iter().fold(0_u64, |sum, task| {
            sum.saturating_add(task.fingerprint.size_bytes)
        });
        let admitted_folders = super::super::admission::count_admitted_folders(
            &tasks,
            admission.empty_directory_count,
        );
        let db_started_ms = self.clock.now_ms();
        let inserted = store_call(&store, {
            let (header, jobs, result, tasks) = (
                header.clone(),
                jobs.clone(),
                admission.clone(),
                tasks.clone(),
            );
            move |store| {
                if jobs.is_empty() {
                    let outcome = store.admit_upload(&header, &result, &tasks)?;
                    return Ok(FolderAdmission {
                        outcome,
                        inserted: Vec::new(),
                        existing: Vec::new(),
                    });
                }
                store.insert_upload_folder_jobs(&header, &jobs, &result, &tasks)
            }
        })
        .await?;
        let db_ms = self.clock.now_ms().saturating_sub(db_started_ms);
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        let folder_admission = match inserted.outcome {
            InsertOutcome::Conflict => return Err(DomainError::RequestConflict),
            InsertOutcome::Replayed(_) => {
                return self
                    .replay_upload_outcome(&store, &account, &request, expected, epoch)
                    .await;
            }
            InsertOutcome::Inserted => inserted,
        };
        admission.items.extend(job_items);
        admission.expanded_file_count = admission.expanded_file_count.saturating_add(job_expanded);
        upload.source.consume(expected, &grants);
        let engine_started_ms = self.clock.now_ms();
        if !tasks.is_empty() {
            self.request(|reply| EngineCommand::RegisterUploads {
                expected: expected.to_string(),
                epoch,
                tasks,
                reply,
            })
            .await?;
        }
        if !folder_admission.inserted.is_empty() {
            let registered: Vec<(UploadFolderJobRecord, Option<String>)> = folder_admission
                .inserted
                .iter()
                .map(|job| {
                    let grant = job_grants.get(&job.job_id).cloned().flatten();
                    (job.clone(), grant)
                })
                .collect();
            self.request(|reply| EngineCommand::RegisterUploadFolders {
                expected: expected.to_string(),
                epoch,
                jobs: registered,
                reply,
            })
            .await?;
        }
        let engine_ms = self.clock.now_ms().saturating_sub(engine_started_ms);
        // LUP-B19: the live row answers a duplicate with 「已在上传列表中」.
        for existing in &folder_admission.existing {
            if let Some(item) = admission
                .items
                .iter_mut()
                .find(|item| item.candidate.display_name == existing.display_name)
            {
                item.error_code = Some("folder_job_exists".into());
            }
        }
        super::super::diag::record_upload_admission(super::super::diag::UploadAdmissionMetrics {
            folders: admitted_folders + folder_admission.inserted.len(),
            files: admitted_files,
            bytes: admitted_bytes,
            scan_ms,
            db_ms,
            engine_ms,
        });
        let folders = folder_admission
            .inserted
            .iter()
            .chain(folder_admission.existing.iter())
            .map(job_view_fresh)
            .collect();
        Ok(UploadEnqueueOutcome { admission, folders })
    }

    // reuse-ignore: replays a upload request from jobs+items; distinct from download enqueue (shared vocabulary only)
    async fn replay_upload_outcome(
        &self,
        store: &std::sync::Arc<dyn crate::transfers::ports::TransferStore>,
        account: &str,
        request: &str,
        expected: &str,
        epoch: u64,
    ) -> Result<UploadEnqueueOutcome, DomainError> {
        let (account, request) = (account.to_string(), request.to_string());
        let mut admission = store_call(store, {
            let (account, request) = (account.clone(), request.clone());
            move |store| store.replay_upload(&account, &request)
        })
        .await?;
        let jobs = store_call(store, move |store| {
            store.replay_upload_folder_jobs(&account, &request)
        })
        .await?;
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        for job in &jobs {
            admission.items.push(UploadAdmissionItem {
                candidate: UploadCandidate {
                    source_grant_id: mypikpak_domain::transfers::SourceGrantId(job.job_id.clone()),
                    kind: UploadCandidateKind::Directory,
                    display_name: job.display_name.clone(),
                    relative_dir: String::new(),
                    file_count: job.files_total.unwrap_or(0) as u32,
                    total_bytes: job.bytes_total.unwrap_or(0),
                },
                upload_id: None,
                error_code: None,
                empty_directory: false,
            });
        }
        Ok(UploadEnqueueOutcome {
            admission,
            folders: jobs.iter().map(job_view_fresh).collect(),
        })
    }

    /// Wire §9 `transfer_upload_folders`.
    pub async fn upload_folders(&self, expected: &str) -> Result<UploadFoldersView, DomainError> {
        let expected = self.local_session(expected)?;
        self.request(|reply| EngineCommand::UploadFoldersSnapshot { expected, reply })
            .await
    }

    /// Wire §9 `transfer_upload_folder_control`; empty ids act on all jobs.
    // reuse-ignore: service facade for job control; parallels the task control facade (shared control vocabulary only)
    pub async fn control_upload_folders(
        &self,
        expected: &str,
        action: FolderControlAction,
        job_ids: Vec<String>,
    ) -> Result<UploadFoldersView, DomainError> {
        let expected = self.local_session(expected)?;
        if job_ids.iter().any(|id| !valid_key(id)) {
            return Err(DomainError::InvalidInput);
        }
        self.require_upload(&expected, UPLOAD_ENQUEUE_OPERATION)?;
        self.request(|reply| EngineCommand::ControlUploadFolders {
            expected,
            action,
            job_ids,
            reply,
        })
        .await
    }

    /// Wire §9 `transfer_upload_folder_failures`, 100 per page.
    pub async fn upload_folder_failures(
        &self,
        expected: &str,
        job_id: &str,
        cursor: Option<String>,
    ) -> Result<(Vec<UploadFolderFailure>, Option<String>), DomainError> {
        let expected = self.local_session(expected)?;
        if !valid_key(job_id) {
            return Err(DomainError::InvalidInput);
        }
        let job_id = job_id.to_string();
        self.request(|reply| EngineCommand::UploadFolderFailures {
            expected,
            job_id,
            cursor,
            reply,
        })
        .await
    }

    /// LUP-B10: the platform count of a large drop reports through here while
    /// the confirm dialog is open. Fire-and-forget: without a live engine the
    /// progress is simply not shown.
    // reuse-ignore: service-side command sender; the SourceGrants port method of the same name reads grant state (name overlap only)
    pub fn folder_scan_progress(&self, grant_id: String, files: u64, bytes: u64, done: bool) {
        self.send_command(EngineCommand::UploadFolderScanProgress {
            key: super::FolderScanKey::Grant(grant_id),
            files,
            bytes,
            done,
            error: None,
        });
    }
}

/// The view of a job as admission answers it: no failures, no speed yet.
// reuse-ignore: builds a fresh job view for the admission answer; name overlap with the view struct only
fn job_view_fresh(job: &UploadFolderJobRecord) -> UploadFolderJobView {
    UploadFolderJobView {
        job_id: job.job_id.clone(),
        position: job.position,
        name: job.display_name.clone(),
        target_folder_id: job.target.clone(),
        target_label: job.target_label.clone(),
        state: match job.state {
            UploadFolderJobState::Counting => UploadFolderJobViewState::Counting,
            UploadFolderJobState::Running => UploadFolderJobViewState::Running,
            UploadFolderJobState::Paused => UploadFolderJobViewState::Paused,
            UploadFolderJobState::Stopped => UploadFolderJobViewState::Stopped,
            UploadFolderJobState::Done => UploadFolderJobViewState::Done,
        },
        reason: job.reason.clone(),
        files_total: job.files_total,
        bytes_total: job.bytes_total,
        files_done: job.files_done + job.files_skipped,
        bytes_done: job.bytes_done,
        files_failed: 0,
        files_skipped: job.files_skipped,
        speed_bps: 0,
        created_at_ms: job.created_at,
        completed_at_ms: job.completed_at,
    }
}

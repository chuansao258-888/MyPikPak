use mypikpak_domain::{
    drive::EntryKind,
    error::DomainError,
    transfers::{
        OperationId, TransferId, TransferRequestRecord, TransferState, UploadAdmission,
        UploadAdmissionItem, UploadCandidate, UploadCandidateKind, UploadId, UploadTaskRecord,
    },
};

use super::ports::{MAX_SOURCE_BYTES, UPLOAD_ENQUEUE_OPERATION, UploadInput};
use crate::drive::DriveService;
use crate::transfers::{
    engine::core::EngineCommand,
    ports::InsertOutcome,
    state::{MAX_FOLDER_DEPTH, MAX_FOLDER_FILES, sanitize_segment, stable_code, valid_key},
    store_call::store_call,
};

impl super::super::service::facade::TransferService {
    pub fn with_upload_session<T>(
        &self,
        expected: &str,
        epoch: u64,
        issue: impl FnOnce() -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| issue())
    }

    pub fn require_upload(&self, expected: &str, operation: &str) -> Result<u64, DomainError> {
        let epoch = self
            .session
            .with_committed_account(expected, None, |epoch, _| Ok(epoch))?;
        if self.upload.is_none() {
            return Err(DomainError::UnsupportedCapability);
        }
        self.capability.require_enabled(operation)?;
        Ok(epoch)
    }

    pub async fn enqueue_upload(
        &self,
        expected: &str,
        input: UploadInput,
    ) -> Result<UploadAdmission, DomainError> {
        if !valid_key(&input.request_id)
            || input.request_id.len() > 128
            || input.grants.is_empty()
            || input.grants.len() > MAX_FOLDER_FILES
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
            let replay =
                store_call(&store, move |store| store.replay_upload(&account, &request)).await?;
            self.session
                .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
            return Ok(replay);
        }
        self.snapshot(expected).await?;
        let label = target_label(&upload.drive, expected, input.target.as_ref()).await?;
        let now = self.clock.unix_ms();
        let mut admission = UploadAdmission {
            request_id: request.clone(),
            items: Vec::new(),
            expanded_file_count: 0,
            empty_directory_count: 0,
        };
        let mut tasks = Vec::new();
        let mut expanded = 0;
        for grant in &grants {
            let (candidate, files, empty) = match upload.source.resolve(expected, grant) {
                Ok(source) => source,
                Err(error) => {
                    admission.items.push(rejected(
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
                admission
                    .items
                    .push(rejected(candidate, DomainError::UploadLimitExceeded));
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
                if file.fingerprint.size_bytes > MAX_SOURCE_BYTES {
                    admission
                        .items
                        .push(rejected(item, DomainError::UploadLimitExceeded));
                    continue;
                }
                if sanitize_segment(&file.name).as_deref() != Some(file.name.as_str())
                    || !valid_relative(&file.relative_dir)
                {
                    admission
                        .items
                        .push(rejected(item, DomainError::InvalidInput));
                    continue;
                }
                let key = format!("{}:{index}", grant.0);
                let token =
                    crate::shared::ids::random_tag(&now.to_le_bytes(), &[expected, &request, &key]);
                let id = TransferId(format!("u-{token}"));
                tasks.push(UploadTaskRecord {
                    transfer_id: id.clone(),
                    account: account.clone(),
                    request_id: request.clone(),
                    item_key: key,
                    grant_id: grant.clone(),
                    source: file.path,
                    fingerprint: file.fingerprint,
                    target: input.target.clone(),
                    target_label: label.clone(),
                    relative_dir: file.relative_dir,
                    name: file.name,
                    operation: OperationId(format!("upload-{token}")),
                    state: TransferState::Queued,
                    bytes: 0,
                    attempt: 0,
                    error: None,
                    created_at: now,
                    completed_at: None,
                    receipt: None,
                    needs_reprobe: false,
                    create_issued: false,
                    remote_file_id: None,
                    remote_task_id: None,
                });
                admission.items.push(UploadAdmissionItem {
                    candidate: item,
                    upload_id: Some(UploadId(id.0)),
                    error_code: None,
                    empty_directory: false,
                });
            }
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
        let admitted_folders = count_admitted_folders(&tasks, admission.empty_directory_count);
        let db_started_ms = self.clock.now_ms();
        let inserted = store_call(&store, {
            let (result, tasks) = (admission.clone(), tasks.clone());
            move |store| store.admit_upload(&header, &result, &tasks)
        })
        .await?;
        let db_ms = self.clock.now_ms().saturating_sub(db_started_ms);
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        match inserted {
            InsertOutcome::Conflict => return Err(DomainError::RequestConflict),
            InsertOutcome::Replayed(_) => {
                return store_call(&store, move |store| store.replay_upload(&account, &request))
                    .await;
            }
            InsertOutcome::Inserted => {}
        }
        upload.source.consume(expected, &grants);
        let engine_started_ms = self.clock.now_ms();
        self.request(|reply| EngineCommand::RegisterUploads {
            expected: expected.to_string(),
            epoch,
            tasks,
            reply,
        })
        .await?;
        let engine_ms = self.clock.now_ms().saturating_sub(engine_started_ms);
        super::diag::record_upload_admission(super::diag::UploadAdmissionMetrics {
            folders: admitted_folders,
            files: admitted_files,
            bytes: admitted_bytes,
            scan_ms,
            db_ms,
            engine_ms,
        });
        Ok(admission)
    }
}

fn count_admitted_folders(tasks: &[UploadTaskRecord], empty_directory_count: u32) -> usize {
    let mut dirs = std::collections::HashSet::new();
    for task in tasks {
        if task.relative_dir.is_empty() {
            continue;
        }
        let mut prefix = String::new();
        for segment in task.relative_dir.split('/') {
            if segment.is_empty() {
                continue;
            }
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(segment);
            dirs.insert(prefix.clone());
        }
    }
    dirs.len().saturating_add(empty_directory_count as usize)
}

pub(super) fn valid_relative(relative: &str) -> bool {
    relative.is_empty()
        || (relative.split('/').count() <= MAX_FOLDER_DEPTH
            && relative
                .split('/')
                .all(|segment| sanitize_segment(segment).as_deref() == Some(segment)))
}

fn rejected(candidate: UploadCandidate, error: DomainError) -> UploadAdmissionItem {
    UploadAdmissionItem {
        candidate,
        upload_id: None,
        error_code: Some(stable_code(error).into()),
        empty_directory: false,
    }
}

pub(super) async fn target_label(
    drive: &DriveService,
    session: &str,
    target: Option<&mypikpak_domain::drive::EntryId>,
) -> Result<String, DomainError> {
    let Some(target) = target else {
        return Ok("根目录".into());
    };
    let entry = drive.get_entry(session, target).await?.entry;
    if entry.kind != EntryKind::Folder {
        return Err(DomainError::InvalidInput);
    }
    sanitize_segment(&entry.name).ok_or(DomainError::DriveInvalidResponse)
}

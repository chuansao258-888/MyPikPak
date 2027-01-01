use super::*;

#[derive(Default)]
pub struct PeerState {
    pub tasks: Vec<CloudTaskRecord>,
    pub created: HashMap<String, CloudTaskRecord>,
    pub create_requests: Vec<CloudCreateRequest>,
    pub create_error: Option<DomainError>,
    /// SPC-B03: `create_error` starts at this 1-based call number; 0 refuses all.
    pub create_error_from: usize,
    pub lost_create_after_effect: bool,
    pub reconcile: Option<CloudTaskResult>,
    pub duplicate_cursor: bool,
    pub list_error: Option<DomainError>,
    pub get_error: Option<DomainError>,
    pub remove_error: Option<DomainError>,
    pub archive_entries: Vec<ArchiveEntry>,
    pub archive_name: String,
    pub archive_encrypted: bool,
    pub archive_default_destination: bool,
    pub archive_password: Option<String>,
    pub archive_error: Option<DomainError>,
    pub extract_error: Option<DomainError>,
    pub extract_lost_after_effect: bool,
    pub extract_initial: Option<ArchiveExtractState>,
    pub extract_final: Option<ArchiveExtractState>,
    pub extract_polls: HashMap<String, (u32, u32)>,
    pub tar: HashMap<String, TarTaskSnapshot>,
    pub tar_create_error: Option<DomainError>,
    pub tar_status_error: Option<DomainError>,
    /// LC-5: pack requests in call order.
    pub tar_requests: Vec<TarPackRequest>,
    pub tar_stop: Option<TarStop>,
    /// BUB-2c: (task_id, delete_files) in call order.
    pub remove_records: Vec<(String, bool)>,
    /// BUB-2d: (phases, delete_files) in call order.
    pub clear_records: Vec<(Vec<String>, bool)>,
    pub clear_error: Option<DomainError>,
    /// CLIP-3b: preview metadata the create reply carries.
    pub receipt_preview: CloudTaskPreview,
}

#[derive(Default)]
pub struct CloudPeer {
    pub state: Mutex<PeerState>,
    pub creates: AtomicUsize,
    pub lists: AtomicUsize,
    pub gets: AtomicUsize,
    pub results: AtomicUsize,
    pub removes: AtomicUsize,
    pub clears: AtomicUsize,
    pub archive_lists: AtomicUsize,
    pub archive_extracts: AtomicUsize,
    pub archive_statuses: AtomicUsize,
    pub tar_creates: AtomicUsize,
    pub tar_statuses: AtomicUsize,
    pub tar_status_in_flight: AtomicUsize,
    pub tar_status_peak: AtomicUsize,
    tar_create_release: Mutex<Option<Arc<tokio::sync::Notify>>>,
    pub tar_create_entered: tokio::sync::Notify,
    tar_status_release: Mutex<Option<Arc<tokio::sync::Notify>>>,
    pub tar_status_entered: tokio::sync::Notify,
}

impl CloudPeer {
    /// BUB-2c: the (task_id, delete_files) pairs the peer observed.
    pub fn remove_records(&self) -> Vec<(String, bool)> {
        self.state.lock().unwrap().remove_records.clone()
    }

    /// BUB-2d: the (phases, delete_files) triples the peer observed.
    pub fn clear_records(&self) -> Vec<(Vec<String>, bool)> {
        self.state.lock().unwrap().clear_records.clone()
    }

    pub fn counters(&self) -> (usize, usize, usize, usize, usize) {
        (
            self.creates.load(Relaxed),
            self.lists.load(Relaxed),
            self.gets.load(Relaxed),
            self.results.load(Relaxed),
            self.removes.load(Relaxed),
        )
    }

    pub fn archive_counters(&self) -> (usize, usize, usize) {
        (
            self.archive_lists.load(Relaxed),
            self.archive_extracts.load(Relaxed),
            self.archive_statuses.load(Relaxed),
        )
    }

    pub fn pause_tar_create(&self) -> Arc<tokio::sync::Notify> {
        let release = Arc::new(tokio::sync::Notify::new());
        *self.tar_create_release.lock().unwrap() = Some(release.clone());
        release
    }

    pub fn pause_tar_status(&self) -> Arc<tokio::sync::Notify> {
        let release = Arc::new(tokio::sync::Notify::new());
        *self.tar_status_release.lock().unwrap() = Some(release.clone());
        release
    }

    pub fn release_tar_status(&self) {
        if let Some(release) = self.tar_status_release.lock().unwrap().take() {
            release.notify_waiters();
        }
    }

    async fn tar_create(
        &self,
        request: &TarPackRequest,
        operation: &OperationId,
    ) -> Result<TarPackReceipt, DomainError> {
        self.tar_creates.fetch_add(1, Relaxed);
        self.tar_create_entered.notify_waiters();
        let release = self.tar_create_release.lock().unwrap().take();
        if let Some(release) = release {
            release.notified().await;
        }
        let mut state = self.state.lock().unwrap();
        state.tar_requests.push(request.clone());
        if let Some(error) = state.tar_create_error {
            return Err(error);
        }
        state
            .tar
            .entry(operation.0.clone())
            .or_insert(TarTaskSnapshot {
                operation_id: operation.clone(),
                state: TarTaskState::Pending,
                file_name: Some(request.file_name.clone()),
                origin_label: request.origin_folder_id.clone(),
                error_code: None,
            });
        Ok(TarPackReceipt {
            remote_task_id: None,
            stopped: state.tar_stop,
        })
    }

    async fn tar_status(&self, operation: &OperationId) -> Result<TarTaskSnapshot, DomainError> {
        self.tar_statuses.fetch_add(1, Relaxed);
        self.tar_status_entered.notify_waiters();
        let in_flight = self.tar_status_in_flight.fetch_add(1, Relaxed) + 1;
        self.tar_status_peak.fetch_max(in_flight, Relaxed);
        let release = self.tar_status_release.lock().unwrap().clone();
        if let Some(release) = release {
            release.notified().await;
        }
        self.tar_status_in_flight.fetch_sub(1, Relaxed);
        let state = self.state.lock().unwrap();
        if let Some(error) = state.tar_status_error {
            return Err(error);
        }
        state
            .tar
            .get(&operation.0)
            .cloned()
            .ok_or(DomainError::TaskNotFound)
    }

    fn create(&self, request: CloudCreateRequest) -> Result<CloudReceipt, DomainError> {
        self.creates.fetch_add(1, Relaxed);
        let mut state = self.state.lock().unwrap();
        state.create_requests.push(request.clone());
        if let Some(error) = state.create_error
            && self.creates.load(Relaxed) > state.create_error_from
        {
            return Err(error);
        }
        let suspicious = request
            .text
            .as_deref()
            .is_some_and(|text| text.to_ascii_lowercase().contains("reject"));
        if suspicious {
            return Err(DomainError::InvalidInput);
        }
        if let Some(task) = state.created.get(&request.operation.0) {
            return Ok(CloudReceipt {
                task_id: task.task_id.clone(),
                preview: CloudTaskPreview::default(),
            });
        }
        let index = state.created.len() + 1;
        let file_name = match request.kind {
            CloudTaskKind::Torrent => request.torrent_display.unwrap_or_else(|| "torrent".into()),
            CloudTaskKind::Url => format!("link-{index}.bin"),
            CloudTaskKind::Magnet => format!("magnet-{index}.bin"),
        };
        let task = CloudTaskRecord {
            task_id: CloudTaskId(format!("task-{index}")),
            kind: request.kind,
            state: CloudTaskState::Queued,
            file_name,
            file_id: None,
            size_bytes: Some(1024),
            progress_permille: 0,
            created_at_unix_ms: None,
            error_code: None,
        };
        state.tasks.push(task.clone());
        state.created.insert(request.operation.0, task.clone());
        if state.lost_create_after_effect {
            return Err(DomainError::OutcomeUnknown);
        }
        Ok(CloudReceipt {
            preview: state.receipt_preview.clone(),
            task_id: task.task_id,
        })
    }

    fn list(&self, request: CloudListRequest) -> Result<CloudPage, DomainError> {
        self.lists.fetch_add(1, Relaxed);
        let state = self.state.lock().unwrap();
        if let Some(error) = state.list_error {
            return Err(error);
        }
        if state.duplicate_cursor {
            let next = request.cursor.as_deref().unwrap_or("0");
            return Ok(CloudPage {
                tasks: state.tasks.iter().take(1).cloned().collect(),
                next_cursor: Some(next.into()),
            });
        }
        let mut tasks: Vec<_> = state
            .tasks
            .iter()
            .filter(|task| match request.scope {
                // The server lists a failed task with the running ones.
                CloudListScope::Active => {
                    task.state.is_active() || task.state == CloudTaskState::Failed
                }
                CloudListScope::Completed => {
                    !task.state.is_active() && task.state != CloudTaskState::Failed
                }
                CloudListScope::All => true,
            })
            .cloned()
            .collect();
        tasks.sort_by(|a, b| a.task_id.0.cmp(&b.task_id.0));
        let offset = request
            .cursor
            .as_deref()
            .map(|value| {
                value
                    .parse::<usize>()
                    .map_err(|_| DomainError::InvalidInput)
            })
            .transpose()?
            .unwrap_or(0);
        let end = offset.saturating_add(3);
        Ok(CloudPage {
            tasks: tasks.iter().skip(offset).take(3).cloned().collect(),
            next_cursor: (end < tasks.len()).then(|| end.to_string()),
        })
    }

    fn task(&self, task: &CloudTaskId) -> Result<CloudTaskRecord, DomainError> {
        self.gets.fetch_add(1, Relaxed);
        let state = self.state.lock().unwrap();
        if let Some(error) = state.get_error {
            return Err(error);
        }
        state
            .tasks
            .iter()
            .find(|record| record.task_id == *task)
            .cloned()
            .ok_or(DomainError::TaskNotFound)
    }

    fn result(&self, operation: &OperationId) -> Result<CloudTaskResult, DomainError> {
        self.results.fetch_add(1, Relaxed);
        let state = self.state.lock().unwrap();
        if let Some(result) = state.reconcile.clone() {
            return Ok(result);
        }
        Ok(match state.created.get(&operation.0) {
            Some(task) => CloudTaskResult::Confirmed(CloudReceipt {
                preview: CloudTaskPreview::default(),
                task_id: task.task_id.clone(),
            }),
            None => CloudTaskResult::Absent,
        })
    }

    fn remove(&self, task: &CloudTaskId, delete_files: bool) -> Result<(), DomainError> {
        self.removes.fetch_add(1, Relaxed);
        let mut state = self.state.lock().unwrap();
        state.remove_records.push((task.0.clone(), delete_files));
        if let Some(error) = state.remove_error {
            return Err(error);
        }
        let removed = state.tasks.iter().any(|record| record.task_id == *task);
        state.tasks.retain(|record| record.task_id != *task);
        state.created.retain(|_, record| record.task_id != *task);
        if removed {
            Ok(())
        } else {
            Err(DomainError::TaskNotFound)
        }
    }

    fn archive_list(&self, request: ArchiveListRequest) -> Result<ArchivePage, DomainError> {
        self.archive_lists.fetch_add(1, Relaxed);
        let state = self.state.lock().unwrap();
        if let Some(error) = state.archive_error {
            return Err(error);
        }
        if state.archive_encrypted {
            let Some(password) = request.password.as_ref() else {
                return Err(DomainError::ArchivePasswordRequired);
            };
            let expected = state
                .archive_password
                .as_deref()
                .unwrap_or("synthetic-pass");
            if password.expose() != expected {
                return Err(DomainError::ArchivePasswordIncorrect);
            }
        }
        let offset = request
            .cursor
            .as_deref()
            .map(|value| {
                value
                    .parse::<usize>()
                    .map_err(|_| DomainError::InvalidInput)
            })
            .transpose()?
            .unwrap_or(0);
        let end = offset.saturating_add(2);
        Ok(ArchivePage {
            archive_name: if state.archive_name.is_empty() {
                "archive.zip".into()
            } else {
                state.archive_name.clone()
            },
            encrypted: state.archive_encrypted,
            uses_default_destination: state.archive_default_destination,
            entries: state
                .archive_entries
                .iter()
                .skip(offset)
                .take(2)
                .cloned()
                .collect(),
            next_cursor: (end < state.archive_entries.len()).then(|| end.to_string()),
        })
    }

    fn archive_start(&self, request: ExtractRequest) -> Result<ExtractReceipt, DomainError> {
        self.archive_extracts.fetch_add(1, Relaxed);
        let mut state = self.state.lock().unwrap();
        if let Some(error) = state.extract_error {
            return Err(error);
        }
        if request.target_folder_id.is_none() != state.archive_default_destination {
            return Err(DomainError::RequestConflict);
        }
        if state.archive_encrypted {
            let expected = state
                .archive_password
                .as_deref()
                .unwrap_or("synthetic-pass");
            if request
                .password
                .as_ref()
                .is_none_or(|password| password.expose() != expected)
            {
                return Err(DomainError::ArchivePasswordIncorrect);
            }
        }
        let total = u32::try_from(request.selected_paths.len()).unwrap_or(0);
        state
            .extract_polls
            .entry(request.operation.0.clone())
            .or_insert((total, 0));
        if state.extract_lost_after_effect {
            return Err(DomainError::OutcomeUnknown);
        }
        Ok(ExtractReceipt {
            extract_id: format!("extract-{}", request.operation.0),
        })
    }

    fn archive_status(&self, operation: &OperationId) -> Result<ExtractStatus, DomainError> {
        self.archive_statuses.fetch_add(1, Relaxed);
        let mut state = self.state.lock().unwrap();
        let initial = state
            .extract_initial
            .unwrap_or(ArchiveExtractState::Extracting);
        let final_state = state
            .extract_final
            .unwrap_or(ArchiveExtractState::Completed);
        let (total, polls) = state
            .extract_polls
            .get_mut(&operation.0)
            .ok_or(DomainError::TaskNotFound)?;
        *polls += 1;
        let state_value = if *polls <= 1 { initial } else { final_state };
        let completed = if state_value == ArchiveExtractState::Completed {
            *total
        } else {
            *total / 2
        };
        let result_folder_id = (state_value == ArchiveExtractState::Completed)
            .then(|| format!("extract-folder-{}", operation.0));
        Ok(ExtractStatus {
            state: state_value,
            completed_count: completed,
            total_count: *total,
            result_folder_id,
            error_code: None,
            progress: None,
        })
    }
}

impl CloudRemote for CloudPeer {
    fn create_tar_pack<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: &'a TarPackRequest,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarPackReceipt> {
        Box::pin(async move { self.tar_create(request, operation).await })
    }

    fn get_tar_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarTaskSnapshot> {
        Box::pin(async move { self.tar_status(operation).await })
    }

    fn create_task<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: CloudCreateRequest,
    ) -> CloudFuture<'a, CloudReceipt> {
        Box::pin(async move { self.create(request) })
    }

    fn list_tasks<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: CloudListRequest,
    ) -> CloudFuture<'a, CloudPage> {
        Box::pin(async move { self.list(request) })
    }

    fn get_task<'a>(
        &'a self,
        _account: &'a AccountScope,
        task: &'a CloudTaskId,
    ) -> CloudFuture<'a, CloudTaskRecord> {
        Box::pin(async move { self.task(task) })
    }

    fn get_task_result<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, CloudTaskResult> {
        Box::pin(async move { self.result(operation) })
    }

    fn remove_task_record<'a>(
        &'a self,
        _account: &'a AccountScope,
        task: &'a CloudTaskId,
        delete_files: bool,
    ) -> CloudFuture<'a, ()> {
        Box::pin(async move { self.remove(task, delete_files) })
    }

    fn clear_tasks<'a>(
        &'a self,
        _account: &'a AccountScope,
        clear: CloudClearRequest,
    ) -> CloudFuture<'a, u32> {
        Box::pin(async move {
            self.clears.fetch_add(1, Relaxed);
            let mut state = self.state.lock().unwrap();
            state.clear_records.push((
                clear
                    .scope
                    .phases()
                    .iter()
                    .map(|phase| (*phase).to_owned())
                    .collect(),
                clear.delete_files,
            ));
            if let Some(error) = state.clear_error {
                return Err(error);
            }
            let phases = clear.scope.phases();
            let wants_completed = phases.contains(&"PHASE_TYPE_COMPLETE");
            let wants_open = phases.iter().any(|phase| *phase != "PHASE_TYPE_COMPLETE");
            let keep = |record: &CloudTaskRecord| match record.state {
                CloudTaskState::Completed => !wants_completed,
                _ => !wants_open,
            };
            let before = state.tasks.len();
            state.tasks.retain(keep);
            state.created.retain(|_, record| keep(record));
            Ok((before - state.tasks.len()) as u32)
        })
    }
}

impl ArchiveRemote for CloudPeer {
    fn list_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: ArchiveListRequest,
    ) -> CloudFuture<'a, ArchivePage> {
        Box::pin(async move { self.archive_list(request) })
    }

    fn start_extract<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: ExtractRequest,
    ) -> CloudFuture<'a, ExtractReceipt> {
        Box::pin(async move { self.archive_start(request) })
    }

    fn get_extract_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, ExtractStatus> {
        Box::pin(async move { self.archive_status(operation) })
    }
}

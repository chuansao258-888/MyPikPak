use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
};

use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
    session::AccountScope,
    transfers::{
        DownloadSourceKind, FolderItem, RequestItem, RequestItemOutcome, StagingState, TransferId,
        TransferRequestRecord, TransferState, TransferTask,
    },
};

use crate::transfers::{
    engine::core::EngineCommand,
    ports::{InsertOutcome, TransferRemote},
    state::{
        MAX_FOLDER_DEPTH, MAX_FOLDER_FILES, item_key, sanitize_segment, stable_code, valid_key,
    },
    store_call::store_call,
    views::{Destination, EnqueueOutcome, PartialFailure},
};

impl super::facade::TransferService {
    pub async fn enqueue_download(
        &self,
        expected: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        destination: Destination,
    ) -> Result<EnqueueOutcome, DomainError> {
        if expected.trim().is_empty()
            || !valid_key(request_id)
            || entry_ids.is_empty()
            || entry_ids.iter().any(|id| !valid_key(&id.0))
            || destination.label.trim().is_empty()
            || destination.key.trim().is_empty()
            || destination.path.0.is_empty()
        {
            return Err(DomainError::InvalidInput);
        }
        let store = self.store()?;
        let mut seen = HashSet::new();
        let entry_ids: Vec<EntryId> = entry_ids
            .into_iter()
            .filter(|id| seen.insert(id.0.clone()))
            .collect();
        let mut digest_ids: Vec<&str> = entry_ids.iter().map(|id| id.0.as_str()).collect();
        digest_ids.sort_unstable();
        let digest = digest_ids
            .iter()
            .copied()
            .chain([destination.key.as_str()])
            .fold(0xcbf29ce484222325u64, |digest, part| {
                (part.len() as u64)
                    .to_le_bytes()
                    .into_iter()
                    .chain(part.bytes())
                    .fold(digest, |hash, byte| {
                        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
                    })
            });
        let digest = format!("{digest:016x}");

        let _admission = self.admission.lock().await;
        let (epoch, account) =
            self.session
                .with_committed_account(expected, None, |epoch, account| {
                    Ok((epoch, account.clone()))
                })?;
        let existing = store_call(&store, {
            let account = account.clone();
            let request_id = request_id.to_string();
            move |store| store.find_request(&account, &request_id)
        })
        .await?;
        if let Some(record) = existing {
            if record.request_digest != digest {
                return Err(DomainError::RequestConflict);
            }
            let accepted_transfer_ids = record
                .items
                .iter()
                .filter_map(|item| item.transfer_id.clone())
                .collect();
            let partial_failures = record
                .items
                .iter()
                .filter(|item| item.outcome == RequestItemOutcome::Rejected)
                .map(|item| PartialFailure {
                    entry_id: item.source_entry_id.clone(),
                    name: item.item_key.split_once('\u{1f}').map_or_else(
                        || item.source_entry_id.0.clone(),
                        |(_, name)| name.to_owned(),
                    ),
                    code: item
                        .error_code
                        .clone()
                        .unwrap_or_else(|| "ipc_failed".into()),
                })
                .collect();
            let snapshot = self.snapshot(expected).await?;
            return Ok(EnqueueOutcome {
                accepted_transfer_ids,
                snapshot,
                partial_failures,
                skipped_existing_count: 0,
            });
        }

        let remote = self.remote()?;
        let now = self.clock.unix_ms();
        let mut tasks = Vec::new();
        let mut items = Vec::new();
        let mut partial_failures = Vec::new();
        let mut accepted_items = HashSet::new();
        let mut skipped_existing_count = 0u64;
        for entry_id in &entry_ids {
            self.session
                .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
            let mut folder_tasks = Vec::new();
            let outcome = self
                .expand_entry(
                    &remote,
                    &account,
                    entry_id,
                    &destination,
                    request_id,
                    now,
                    &mut folder_tasks,
                    &mut skipped_existing_count,
                )
                .await;
            let mut folder_items = HashSet::new();
            folder_tasks.retain(|task| {
                let key = item_key(&task.source_entry_id.0, &task.relative_dir);
                !accepted_items.contains(&key) && folder_items.insert(key)
            });
            let outcome = if tasks.len() + folder_tasks.len() > MAX_FOLDER_FILES {
                Err(("transfer_folder_limit", entry_id.0.clone()))
            } else {
                outcome
            };
            match outcome {
                Ok(()) => {
                    accepted_items.extend(folder_items);
                    for task in folder_tasks {
                        items.push(RequestItem {
                            item_key: item_key(&task.source_entry_id.0, &task.relative_dir),
                            source_entry_id: task.source_entry_id.clone(),
                            outcome: RequestItemOutcome::Accepted,
                            transfer_id: Some(task.transfer_id.clone()),
                            error_code: None,
                        });
                        tasks.push(task);
                    }
                }
                Err((code, name)) => {
                    items.push(RequestItem {
                        item_key: format!("rejected:{}\u{1f}{name}", entry_id.0),
                        source_entry_id: entry_id.clone(),
                        outcome: RequestItemOutcome::Rejected,
                        transfer_id: None,
                        error_code: Some(code.to_string()),
                    });
                    partial_failures.push(PartialFailure {
                        entry_id: entry_id.clone(),
                        name,
                        code: code.to_string(),
                    });
                }
            }
        }
        let record = TransferRequestRecord {
            account_scope: account.clone(),
            request_id: request_id.to_string(),
            request_digest: digest,
            created_at_ms: now,
            items,
        };
        let accepted_transfer_ids: Vec<TransferId> =
            tasks.iter().map(|task| task.transfer_id.clone()).collect();
        self.snapshot(expected).await?;
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        let inserted = store_call(&store, {
            let record = record.clone();
            let tasks = tasks.clone();
            move |store| store.insert_request_and_tasks(&record, &tasks)
        })
        .await?;
        match inserted {
            InsertOutcome::Inserted => {}
            InsertOutcome::Conflict => return Err(DomainError::RequestConflict),
            InsertOutcome::Replayed(replayed) => {
                let accepted_transfer_ids = replayed
                    .items
                    .iter()
                    .filter_map(|item| item.transfer_id.clone())
                    .collect();
                let partial_failures = replayed
                    .items
                    .iter()
                    .filter(|item| item.outcome == RequestItemOutcome::Rejected)
                    .map(|item| PartialFailure {
                        entry_id: item.source_entry_id.clone(),
                        name: item.item_key.split_once('\u{1f}').map_or_else(
                            || item.source_entry_id.0.clone(),
                            |(_, name)| name.to_owned(),
                        ),
                        code: item
                            .error_code
                            .clone()
                            .unwrap_or_else(|| "ipc_failed".into()),
                    })
                    .collect();
                let snapshot = self.snapshot(expected).await?;
                return Ok(EnqueueOutcome {
                    accepted_transfer_ids,
                    snapshot,
                    partial_failures,
                    skipped_existing_count: 0,
                });
            }
        }
        let snapshot = self
            .request(|reply| EngineCommand::Register {
                expected: expected.to_string(),
                epoch,
                tasks,
                reply,
            })
            .await?;
        Ok(EnqueueOutcome {
            accepted_transfer_ids,
            snapshot,
            partial_failures,
            skipped_existing_count,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn expand_entry(
        &self,
        remote: &Arc<dyn TransferRemote>,
        account: &AccountScope,
        entry_id: &EntryId,
        destination: &Destination,
        request_id: &str,
        now: u64,
        tasks: &mut Vec<TransferTask>,
        skipped_existing: &mut u64,
    ) -> Result<(), (&'static str, String)> {
        let source = remote
            .resolve_source(account, entry_id)
            .await
            .map_err(|error| (stable_code(error), entry_id.0.clone()))?;
        // FB-20: scrape staging files are never enqueued.
        if mypikpak_domain::drive::is_internal_staging_name(&source.name) {
            return Ok(());
        }
        match source.kind {
            DownloadSourceKind::File => {
                let task = self.task_from_source(
                    account,
                    entry_id,
                    &source.name,
                    source.category,
                    &source.identity,
                    source.size_bytes,
                    "",
                    destination,
                    request_id,
                    now,
                )?;
                // FB-24: an entry whose final path already exists is skipped, never renamed.
                if matches!(
                    self.files
                        .inspect_candidate(&destination.path, "", &task.display_name)
                        .await,
                    Ok(crate::transfers::ports::CandidateState::Present { .. })
                ) {
                    *skipped_existing += 1;
                } else {
                    tasks.push(task);
                }
                Ok(())
            }
            DownloadSourceKind::Folder => {
                let folder_name =
                    sanitize_segment(&source.name).ok_or(("invalid_input", source.name.clone()))?;
                let mut queue: VecDeque<(EntryId, String, usize)> =
                    VecDeque::from([(entry_id.clone(), folder_name, 1)]);
                let mut file_count = 0usize;
                let mut page_count = 0;
                let base_len = tasks.len();
                while let Some((folder_id, dir, depth)) = queue.pop_front() {
                    if depth > MAX_FOLDER_DEPTH {
                        tasks.truncate(base_len);
                        return Err(("transfer_folder_limit", source.name.clone()));
                    }
                    let mut cursor: Option<String> = None;
                    let mut seen_cursors = HashSet::new();
                    loop {
                        page_count += 1;
                        if page_count > MAX_FOLDER_FILES {
                            tasks.truncate(base_len);
                            return Err(("transfer_folder_limit", source.name.clone()));
                        }
                        let page: mypikpak_domain::transfers::FolderPage = remote
                            .list_folder_children(account, &folder_id, cursor.as_deref())
                            .await
                            .map_err(|error| {
                                tasks.truncate(base_len);
                                (stable_code(error), source.name.clone())
                            })?;
                        for FolderItem {
                            entry: child,
                            identity,
                        } in page.items
                        {
                            // FB-20: staging files are excluded from folder walks too.
                            if mypikpak_domain::drive::is_internal_staging_name(&child.name) {
                                continue;
                            }
                            match child.kind {
                                mypikpak_domain::drive::EntryKind::Folder => {
                                    let segment =
                                        sanitize_segment(&child.name).ok_or_else(|| {
                                            tasks.truncate(base_len);
                                            ("invalid_input", source.name.clone())
                                        })?;
                                    queue.push_back((
                                        child.id,
                                        format!("{dir}/{segment}"),
                                        depth + 1,
                                    ));
                                }
                                mypikpak_domain::drive::EntryKind::File => {
                                    file_count += 1;
                                    if file_count > MAX_FOLDER_FILES {
                                        tasks.truncate(base_len);
                                        return Err(("transfer_folder_limit", source.name.clone()));
                                    }
                                    // TRF-D05: the listing row already carries the
                                    // identity and size, so a folder costs one request
                                    // per page, not one per file. A row without an
                                    // identity is resolved on its own at enqueue time.
                                    let (identity, size_bytes) = match identity {
                                        Some(identity) => (identity, child.size_bytes),
                                        None => {
                                            let resolved = remote
                                                .resolve_source(account, &child.id)
                                                .await
                                                .map_err(|error| {
                                                    tasks.truncate(base_len);
                                                    (stable_code(error), source.name.clone())
                                                })?;
                                            (resolved.identity, resolved.size_bytes)
                                        }
                                    };
                                    let task = self
                                        .task_from_source(
                                            account,
                                            &child.id,
                                            &child.name,
                                            child.category,
                                            &identity,
                                            size_bytes,
                                            &dir,
                                            destination,
                                            request_id,
                                            now,
                                        )
                                        .inspect_err(|_| tasks.truncate(base_len))?;
                                    if matches!(
                                        self.files
                                            .inspect_candidate(
                                                &destination.path,
                                                &dir,
                                                &task.display_name,
                                            )
                                            .await,
                                        Ok(crate::transfers::ports::CandidateState::Present { .. })
                                    ) {
                                        *skipped_existing += 1;
                                    } else {
                                        tasks.push(task);
                                    }
                                }
                            }
                        }
                        match page.next_cursor {
                            None => break,
                            Some(next) => {
                                if !seen_cursors.insert(next.clone()) {
                                    tasks.truncate(base_len);
                                    return Err(("drive_invalid_response", source.name.clone()));
                                }
                                cursor = Some(next);
                            }
                        }
                    }
                }
                Ok(())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn task_from_source(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        name: &str,
        category: EntryCategory,
        identity: &str,
        size_bytes: Option<u64>,
        relative_dir: &str,
        destination: &Destination,
        request_id: &str,
        now: u64,
    ) -> Result<TransferTask, (&'static str, String)> {
        if sanitize_segment(name).is_none() {
            return Err(("invalid_input", name.to_string()));
        }
        let Some(total) = size_bytes else {
            return Err(("drive_invalid_response", name.to_string()));
        };
        let key = item_key(&entry_id.0, relative_dir);
        Ok(TransferTask {
            transfer_id: TransferId(format!(
                "t-{}",
                crate::shared::ids::random_tag(&now.to_le_bytes(), &[account, request_id, &key])
            )),
            account_scope: account.clone(),
            request_id: request_id.to_string(),
            source_entry_id: entry_id.clone(),
            source_identity: identity.to_string(),
            display_name: name.to_string(),
            category,
            relative_dir: relative_dir.to_string(),
            total_bytes: Some(total),
            transferred_bytes: 0,
            state: TransferState::Queued,
            staging_state: StagingState::None,
            staging: None,
            destination_path: destination.path.clone(),
            destination_label: destination.label.clone(),
            commit: None,
            final_file: None,
            removal_intent: false,
            error_code: None,
            created_at_ms: now,
            updated_at_ms: now,
            completed_at_ms: None,
        })
    }
}

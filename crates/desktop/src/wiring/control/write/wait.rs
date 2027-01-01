//! Subscription-based waiting for queued transfers.
use super::super::{areas::Call, errors::to_control_error, read::EventSink};
use super::transfers::{TransfersContext, emit_rows, job_to_row, task_to_row, wait_ended};
use mypikpak_core::transfers::{TransferEvent, TransferUpdate};
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRow, ControlWait,
        TransferRow,
    },
    drive::{DriveEntry, EntryId},
    limits::CONTROL_WAIT_EVENT_INTERVAL_MS,
    transfers::{TransferKind, TransferState},
};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tokio::time::timeout;

// reuse-ignore: CLI control handler/adapter for for_transfers; distinct from run
pub async fn for_transfers(
    ctx: &dyn TransfersContext,
    call: &Call<'_>,
    ids: &[String],
    wait: ControlWait,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let wanted: HashSet<String> = ids.iter().cloned().collect();
    let mut stream = if wait == ControlWait::Queued || wanted.is_empty() {
        None
    } else {
        match ctx.subscribe(call.session_id).await {
            Ok(stream) => Some(stream),
            Err(e) => return (ControlOutcome::Error(to_control_error(e)), 0),
        }
    };
    let snapshot = match ctx.snapshot(call.session_id).await {
        Ok(s) => s,
        Err(e) => return (ControlOutcome::Error(to_control_error(e)), 0),
    };
    let initial_revision = snapshot.revision;
    let folders = match ctx.upload_folders(call.session_id).await {
        Ok(s) => s,
        Err(e) => return (ControlOutcome::Error(to_control_error(e)), 0),
    };
    let mut folder_revision = folders.revision;
    let mut task_revision = initial_revision;
    let mut target_folders: HashMap<String, Option<EntryId>> = snapshot
        .tasks
        .iter()
        .filter(|task| wanted.contains(&task.transfer_id.0))
        .map(|task| {
            let folder = task
                .upload
                .as_ref()
                .and_then(|upload| upload.target_folder_id.clone());
            (task.transfer_id.0.clone(), folder)
        })
        .chain(
            folders
                .jobs
                .iter()
                .filter(|job| wanted.contains(&job.job_id))
                .map(|job| (job.job_id.clone(), job.target_folder_id.clone())),
        )
        .collect();
    let mut listed_folders: HashMap<Option<EntryId>, Vec<DriveEntry>> = HashMap::new();
    let mut rows: HashMap<String, TransferRow> = snapshot
        .tasks
        .iter()
        .map(task_to_row)
        .chain(folders.jobs.iter().map(job_to_row))
        .filter(|row| wanted.contains(&row.id))
        .map(|row| (row.id.clone(), row))
        .collect();
    if rows.len() != wanted.len() {
        let mut error = ControlError::new(
            ControlErrorCode::NotFound,
            "A queued transfer was not found.",
            "Check the transfer queue; work may continue.",
        );
        error.details = ids
            .iter()
            .filter(|id| !rows.contains_key(*id))
            .cloned()
            .collect();
        return (ControlOutcome::Error(error), 0);
    }
    let mut count = 0u64;
    if wait != ControlWait::Done {
        let initial: Vec<_> = ids
            .iter()
            .filter_map(|id| rows.get(id).cloned().map(ControlRow::Transfer))
            .collect();
        count = initial.len() as u64;
        if emit_rows(initial, sink).await != count {
            return (
                ControlOutcome::Data(ControlData::Written {
                    rows: count,
                    dry_run: false,
                }),
                count,
            );
        }
    }
    if wait == ControlWait::Queued {
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: count,
                dry_run: false,
            }),
            count,
        );
    }
    let mut last_sent: HashMap<String, u64> = HashMap::new();
    let mut pending: HashMap<String, TransferRow> = HashMap::new();
    loop {
        if rows.len() == wanted.len() && rows.values().all(|row| wait_ended(row.state)) {
            if wait == ControlWait::Follow && !pending.is_empty() {
                let now = ctx.monotonic_ms();
                let ready: Vec<_> = pending.keys().cloned().collect();
                for id in ready {
                    if let Some(row) = pending.remove(&id) {
                        if !sink.send_changed(ControlRow::Transfer(row)).await {
                            return (
                                ControlOutcome::Data(ControlData::Written {
                                    rows: count,
                                    dry_run: false,
                                }),
                                count,
                            );
                        }
                        last_sent.insert(id, now);
                    }
                }
            }
            break;
        }
        let Some(receiver) = stream.as_mut() else {
            break;
        };
        let event = if pending.is_empty() {
            tokio::select! {
                _ = sink.closed() => {
                    return (
                        ControlOutcome::Data(ControlData::Written {
                            rows: count,
                            dry_run: false,
                        }),
                        count,
                    );
                }
                ev = receiver.recv() => ev,
            }
        } else {
            let now = ctx.monotonic_ms();
            let wait_ms = pending
                .keys()
                .map(|id| {
                    let elapsed = now.saturating_sub(*last_sent.get(id).unwrap_or(&0));
                    CONTROL_WAIT_EVENT_INTERVAL_MS.saturating_sub(elapsed)
                })
                .min()
                .unwrap_or(CONTROL_WAIT_EVENT_INTERVAL_MS);
            match timeout(Duration::from_millis(wait_ms), receiver.recv()).await {
                Ok(event) => event,
                Err(_) => {
                    let now = ctx.monotonic_ms();
                    let ready: Vec<_> = pending
                        .keys()
                        .filter(|id| {
                            now.saturating_sub(*last_sent.get(*id).unwrap_or(&0))
                                >= CONTROL_WAIT_EVENT_INTERVAL_MS
                        })
                        .cloned()
                        .collect();
                    let to_flush = if ready.is_empty() {
                        pending.keys().cloned().collect()
                    } else {
                        ready
                    };
                    for id in to_flush {
                        if let Some(row) = pending.remove(&id) {
                            if !sink.send_changed(ControlRow::Transfer(row)).await {
                                return (
                                    ControlOutcome::Data(ControlData::Written {
                                        rows: count,
                                        dry_run: false,
                                    }),
                                    count,
                                );
                            }
                            last_sent.insert(id, now);
                        }
                    }
                    continue;
                }
            }
        };
        let Some(event) = event else {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Failed,
                    "The transfer stream ended.",
                    "Check the transfer queue; work continues.",
                )),
                count,
            );
        };
        let mut changed = Vec::new();
        match event {
            TransferEvent::Snapshot(snapshot) => {
                if snapshot.revision > task_revision {
                    task_revision = snapshot.revision;
                    changed.extend(snapshot.tasks.iter().map(task_to_row));
                }
            }
            TransferEvent::Delta {
                update: TransferUpdate::Task(task),
                revision,
                ..
            } => {
                if revision > task_revision {
                    task_revision = revision;
                    if wanted.contains(&task.transfer_id.0) {
                        target_folders.insert(
                            task.transfer_id.0.clone(),
                            task.upload
                                .as_ref()
                                .and_then(|upload| upload.target_folder_id.clone()),
                        );
                    }
                    changed.push(task_to_row(&task));
                }
            }
            TransferEvent::Delta {
                update: TransferUpdate::Removed(id),
                revision,
                ..
            } => {
                if revision > task_revision {
                    task_revision = revision;
                    if let Some(mut row) = rows.get(&id.0).cloned() {
                        row.state = TransferState::Removed;
                        changed.push(row);
                    }
                }
            }
            TransferEvent::Folders {
                changed: jobs,
                removed,
                revision,
                ..
            } => {
                if revision > folder_revision {
                    folder_revision = revision;
                    changed.extend(jobs.iter().map(job_to_row));
                    for id in removed {
                        if let Some(mut row) = rows.get(&id).cloned() {
                            row.state = TransferState::Removed;
                            changed.push(row);
                        }
                    }
                }
            }
            TransferEvent::ResyncRequired { .. } => {
                let mut present = HashSet::new();
                match ctx.snapshot(call.session_id).await {
                    Ok(snapshot) => {
                        task_revision = snapshot.revision;
                        present
                            .extend(snapshot.tasks.iter().map(|task| task.transfer_id.0.clone()));
                        changed.extend(snapshot.tasks.iter().map(task_to_row));
                    }
                    Err(e) => return (ControlOutcome::Error(to_control_error(e)), count),
                }
                match ctx.upload_folders(call.session_id).await {
                    Ok(folders) => {
                        folder_revision = folders.revision;
                        present.extend(folders.jobs.iter().map(|job| job.job_id.clone()));
                        changed.extend(folders.jobs.iter().map(job_to_row));
                    }
                    Err(e) => return (ControlOutcome::Error(to_control_error(e)), count),
                }
                for (id, row) in &rows {
                    if !present.contains(id) {
                        let mut removed = row.clone();
                        removed.state = TransferState::Removed;
                        changed.push(removed);
                    }
                }
            }
            _ => {}
        }
        for row in changed {
            if !wanted.contains(&row.id) || rows.get(&row.id) == Some(&row) {
                continue;
            }
            rows.insert(row.id.clone(), row.clone());
            if wait == ControlWait::Follow {
                let mut row = row;
                fill_upload_entry_id(
                    ctx,
                    call.session_id,
                    &mut row,
                    &target_folders,
                    &mut listed_folders,
                )
                .await;
                let now = ctx.monotonic_ms();
                if last_sent
                    .get(&row.id)
                    .is_none_or(|last| now.saturating_sub(*last) >= CONTROL_WAIT_EVENT_INTERVAL_MS)
                {
                    if !sink.send_changed(ControlRow::Transfer(row.clone())).await {
                        return (
                            ControlOutcome::Data(ControlData::Written {
                                rows: count,
                                dry_run: false,
                            }),
                            count,
                        );
                    }
                    last_sent.insert(row.id.clone(), now);
                    pending.remove(&row.id);
                } else {
                    pending.insert(row.id.clone(), row);
                }
            }
        }
    }
    if wait == ControlWait::Done {
        for row in rows.values_mut() {
            fill_upload_entry_id(
                ctx,
                call.session_id,
                row,
                &target_folders,
                &mut listed_folders,
            )
            .await;
        }
        let final_rows = ids
            .iter()
            .filter_map(|id| rows.get(id).cloned().map(ControlRow::Transfer))
            .collect();
        count = emit_rows(final_rows, sink).await;
    }
    let failed: Vec<_> = ids
        .iter()
        .filter(|id| {
            rows.get(*id)
                .is_some_and(|row| row.state != TransferState::Completed)
        })
        .cloned()
        .collect();
    if !failed.is_empty() {
        let all_failed = failed.len() == wanted.len();
        let single_error = failed
            .first()
            .and_then(|id| rows.get(id))
            .and_then(|row| row.error_code.as_deref());
        let code = if all_failed {
            super::common::transfer_error_code(single_error)
        } else {
            ControlErrorCode::PartFailed
        };
        let mut error = ControlError::new(
            code,
            "Transfers did not complete.",
            "Inspect the named transfers in the queue.",
        );
        error.details = failed;
        return (ControlOutcome::Error(error), count);
    }
    (
        ControlOutcome::Data(ControlData::Written {
            rows: count,
            dry_run: false,
        }),
        count,
    )
}

async fn fill_upload_entry_id(
    ctx: &dyn TransfersContext,
    session_id: &str,
    row: &mut TransferRow,
    target_folders: &HashMap<String, Option<EntryId>>,
    listed_folders: &mut HashMap<Option<EntryId>, Vec<DriveEntry>>,
) {
    if row.kind != TransferKind::Upload
        || row.state != TransferState::Completed
        || row.entry_id.is_some()
    {
        return;
    }
    let folder = target_folders.get(&row.id).cloned().flatten();
    let entries = if let Some(cached) = listed_folders.get(&folder) {
        cached
    } else {
        let fetched = ctx
            .list_folder_strict(session_id, folder.clone())
            .await
            .unwrap_or_default();
        listed_folders.entry(folder).or_insert(fetched)
    };
    if let Some(found) = entries.iter().find(|entry| entry.name == row.name) {
        row.entry_id = Some(found.id.0.clone());
    }
}

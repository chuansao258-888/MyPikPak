use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use mypikpak_domain::{
    error::DomainError,
    transfers::{StagingFile, TransferTask},
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
};

use crate::transfers::{
    engine::core::WorkerReport,
    ports::{Clock, CommitOutcome, SegmentCheckpoint, TransferFileSystem, TransferRemote},
    rate::RateLimiter,
    state::{SEGMENT_THRESHOLD_BYTES, SEGMENTS_PER_FILE},
};

use super::{
    segments::{SegmentTaskParams, partition_segments, run_segment},
    stream::{resolve_valid_source, run_single_stream},
};

pub(in crate::transfers) struct WorkerContext {
    pub(in crate::transfers) task: TransferTask,
    pub(in crate::transfers) attempt: u64,
    pub(in crate::transfers) initial_candidate: String,
    pub(in crate::transfers) remote: Option<Arc<dyn TransferRemote>>,
    pub(in crate::transfers) files: Arc<dyn TransferFileSystem>,
    pub(in crate::transfers) rate: Arc<RateLimiter>,
    pub(in crate::transfers) clock: Arc<dyn Clock>,
    pub(in crate::transfers) reports: mpsc::UnboundedSender<WorkerReport>,
    pub(in crate::transfers) stop: mpsc::Receiver<()>,
    pub(in crate::transfers) connections: Arc<tokio::sync::Semaphore>,
    pub(in crate::transfers) segments: Vec<SegmentCheckpoint>,
}

pub(in crate::transfers) async fn run_worker(mut context: WorkerContext) {
    let id = context.task.transfer_id.clone();
    let attempt = context.attempt;
    let account = context.task.account_scope.clone();
    let mut total = context.task.total_bytes.unwrap_or(0);
    let offset = context.task.transferred_bytes;
    let mut identity = context.task.source_identity.clone();
    let Some(remote) = context.remote.clone() else {
        let _ = context.reports.send(WorkerReport::Failed {
            id,
            attempt,
            error: DomainError::UnsupportedCapability,
        });
        return;
    };
    let Some(staging) = context.task.staging.clone() else {
        let _ = context.reports.send(WorkerReport::Failed {
            id,
            attempt,
            error: DomainError::FileFailed,
        });
        return;
    };
    let source = match resolve_valid_source(
        &context,
        &remote,
        &mut identity,
        &mut total,
        offset > 0 || !context.segments.is_empty(),
    )
    .await
    {
        Ok(source) => source,
        Err(report) => {
            let _ = context.reports.send(report);
            return;
        }
    };
    let token = source.token.clone().unwrap();

    let (transferred, staging_identity) = if total >= SEGMENT_THRESHOLD_BYTES {
        let mut segments = context.segments.clone();
        let mut preopened_seg0 = None;
        let mut fallback_stream = None;

        if segments.is_empty() {
            let planned = partition_segments(total, SEGMENTS_PER_FILE);
            let seg0_end = planned[0].end_offset;
            let _permit = Arc::clone(&context.connections).acquire_owned().await;
            let mut refreshed = false;
            let mut cur_token = token.clone();
            loop {
                match remote.open_stream(&account, &cur_token, 0, seg0_end).await {
                    Ok(stream)
                        if stream.start == 0
                            && stream.end == total
                            && stream.total == total
                            && stream.identity == identity
                            && seg0_end < total =>
                    {
                        fallback_stream = Some(stream);
                        break;
                    }
                    Ok(stream)
                        if stream.start == 0
                            && stream.end == seg0_end
                            && stream.total == total
                            && stream.identity == identity =>
                    {
                        preopened_seg0 = Some(stream);
                        segments = planned;
                        break;
                    }
                    Ok(_) => {
                        let _ = context
                            .reports
                            .send(WorkerReport::RangeMismatch { id, attempt });
                        return;
                    }
                    Err(DomainError::TransferSourceExpired) if !refreshed => {
                        refreshed = true;
                        match resolve_valid_source(
                            &context,
                            &remote,
                            &mut identity,
                            &mut total,
                            false,
                        )
                        .await
                        {
                            Ok(src) => cur_token = src.token.unwrap(),
                            Err(report) => {
                                let _ = context.reports.send(report);
                                return;
                            }
                        }
                    }
                    Err(error) => {
                        let _ = context
                            .reports
                            .send(WorkerReport::Failed { id, attempt, error });
                        return;
                    }
                }
            }
            if fallback_stream.is_none() {
                let (reply, ack) = oneshot::channel();
                let _ = context.reports.send(WorkerReport::SegmentsInitialized {
                    id: id.clone(),
                    attempt,
                    segments: segments.clone(),
                    reply,
                });
                if !ack.await.unwrap_or(false) {
                    return;
                }
            }
        }

        if let Some(stream) = fallback_stream {
            match run_single_stream(&mut context, &staging, 0, total, stream).await {
                Ok(done) => done,
                Err(Some(report)) => {
                    let _ = context.reports.send(report);
                    return;
                }
                Err(None) => return,
            }
        } else {
            let writer = match context.files.open_segmented(&staging.path, total).await {
                Ok(writer) => writer,
                Err(error) => {
                    let _ = context
                        .reports
                        .send(WorkerReport::Failed { id, attempt, error });
                    return;
                }
            };
            let initial_sum: u64 = segments.iter().map(|s| s.downloaded_bytes).sum();
            let total_transferred = Arc::new(AtomicU64::new(initial_sum));
            let (stop_tx, stop_rx) = watch::channel(false);
            let mut join_set = JoinSet::new();
            for seg in segments {
                if seg.downloaded_bytes >= seg.end_offset - seg.start_offset {
                    continue;
                }
                let preopened = if seg.segment_index == 0 {
                    preopened_seg0.take()
                } else {
                    None
                };
                join_set.spawn(run_segment(SegmentTaskParams {
                    id: id.clone(),
                    attempt,
                    account: account.clone(),
                    entry_id: context.task.source_entry_id.clone(),
                    identity: identity.clone(),
                    total,
                    token: token.clone(),
                    remote: Arc::clone(&remote),
                    writer: Arc::clone(&writer),
                    rate: Arc::clone(&context.rate),
                    clock: Arc::clone(&context.clock),
                    connections: Arc::clone(&context.connections),
                    reports: context.reports.clone(),
                    total_transferred: Arc::clone(&total_transferred),
                    stop: stop_rx.clone(),
                    segment: seg,
                    preopened,
                }));
            }
            let mut fatal_error: Option<DomainError> = None;
            let mut stopped = false;
            loop {
                tokio::select! {
                    joined = join_set.join_next() => {
                        match joined {
                            None => break,
                            Some(Ok(Ok(()))) => {}
                            Some(Ok(Err(DomainError::Cancelled))) => {
                                stopped = true;
                            }
                            Some(Ok(Err(error))) => {
                                if fatal_error.is_none() {
                                    fatal_error = Some(error);
                                    let _ = stop_tx.send(true);
                                }
                            }
                            Some(Err(_)) => {
                                if fatal_error.is_none() {
                                    fatal_error = Some(DomainError::NetworkFailed);
                                    let _ = stop_tx.send(true);
                                }
                            }
                        }
                    }
                    _ = context.stop.recv(), if !stopped => {
                        stopped = true;
                        let _ = stop_tx.send(true);
                    }
                }
            }
            if let Some(error) = fatal_error {
                let _ = writer.close().await;
                let report = if error == DomainError::TransferSourceMismatch {
                    WorkerReport::RangeMismatch { id, attempt }
                } else {
                    WorkerReport::Failed { id, attempt, error }
                };
                let _ = context.reports.send(report);
                return;
            }
            if stopped {
                let synced = writer.sync_data().await;
                let closed = writer.close().await;
                let report = match synced.and(closed) {
                    Ok(_) => WorkerReport::Stopped {
                        id,
                        attempt,
                        bytes: total_transferred.load(Ordering::Acquire),
                    },
                    Err(error) => WorkerReport::Failed { id, attempt, error },
                };
                let _ = context.reports.send(report);
                return;
            }
            let final_bytes = total_transferred.load(Ordering::Acquire);
            if final_bytes != total {
                let _ = writer.close().await;
                let _ = context.reports.send(WorkerReport::Failed {
                    id,
                    attempt,
                    error: DomainError::FileFailed,
                });
                return;
            }
            let staging_identity = match writer.sync_data().await {
                Ok(identity) => identity,
                Err(error) => {
                    let _ = writer.close().await;
                    let _ = context
                        .reports
                        .send(WorkerReport::Failed { id, attempt, error });
                    return;
                }
            };
            if let Err(error) = writer.close().await {
                let _ = context
                    .reports
                    .send(WorkerReport::Failed { id, attempt, error });
                return;
            }
            (final_bytes, staging_identity)
        }
    } else {
        let mut refreshed = false;
        let mut cur_token = token;
        let stream = loop {
            match remote
                .open_stream(&account, &cur_token, offset, total - offset)
                .await
            {
                Ok(stream)
                    if stream.start == offset
                        && stream.end == total
                        && stream.total == total
                        && stream.identity == identity =>
                {
                    break stream;
                }
                Ok(_) => {
                    let _ = context
                        .reports
                        .send(WorkerReport::RangeMismatch { id, attempt });
                    return;
                }
                Err(DomainError::TransferSourceExpired) if !refreshed => {
                    refreshed = true;
                    match resolve_valid_source(
                        &context,
                        &remote,
                        &mut identity,
                        &mut total,
                        offset > 0,
                    )
                    .await
                    {
                        Ok(src) => cur_token = src.token.unwrap(),
                        Err(report) => {
                            let _ = context.reports.send(report);
                            return;
                        }
                    }
                }
                Err(error) => {
                    let _ = context
                        .reports
                        .send(WorkerReport::Failed { id, attempt, error });
                    return;
                }
            }
        };
        match run_single_stream(&mut context, &staging, offset, total, stream).await {
            Ok(done) => done,
            Err(Some(report)) => {
                let _ = context.reports.send(report);
                return;
            }
            Err(None) => return,
        }
    };
    let (proceed_tx, proceed_rx) = oneshot::channel();
    let _ = context.reports.send(WorkerReport::BytesComplete {
        id: id.clone(),
        attempt,
        bytes: transferred,
        identity: staging_identity.clone(),
        reply: proceed_tx,
    });
    if !proceed_rx.await.unwrap_or(false) {
        return;
    }
    let staging = StagingFile {
        identity: staging_identity,
        ..staging
    };
    let destination = context.task.destination_path.clone();
    let relative_dir = context.task.relative_dir.clone();
    if let Err(error) = context
        .files
        .create_directory(&destination, &relative_dir)
        .await
    {
        let _ = context
            .reports
            .send(WorkerReport::Failed { id, attempt, error });
        return;
    }
    let prepared = match context
        .files
        .prepare_commit(&staging, &destination, &relative_dir, &staging.owner)
        .await
    {
        Ok(prepared) => prepared,
        Err(error) => {
            let _ = context
                .reports
                .send(WorkerReport::Failed { id, attempt, error });
            return;
        }
    };
    let (permit_tx, permit_rx) = oneshot::channel();
    let _ = context.reports.send(WorkerReport::Permit {
        id: id.clone(),
        attempt,
        prepared: prepared.clone(),
        reply: permit_tx,
    });
    if !permit_rx.await.unwrap_or(false) {
        if prepared.cross_volume {
            let _ = context.files.discard_prepared(&prepared).await;
        }
        return;
    }
    let mut candidate = context.initial_candidate.clone();
    loop {
        match context
            .files
            .finalize_commit(&prepared, &destination, &relative_dir, &candidate)
            .await
        {
            Ok(CommitOutcome::Committed(final_file)) => {
                let _ = context.reports.send(WorkerReport::Committed {
                    id,
                    attempt,
                    final_file,
                });
                return;
            }
            Ok(CommitOutcome::NameTaken) => {
                let (next_tx, next_rx) = oneshot::channel();
                let _ = context.reports.send(WorkerReport::NextCandidate {
                    id: id.clone(),
                    attempt,
                    reply: next_tx,
                });
                candidate = next_rx.await.unwrap_or_default();
                if candidate.is_empty() {
                    return;
                }
            }
            Err(error) => {
                let _ = context
                    .reports
                    .send(WorkerReport::Failed { id, attempt, error });
                return;
            }
        }
    }
}

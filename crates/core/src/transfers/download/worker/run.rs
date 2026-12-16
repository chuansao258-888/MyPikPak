use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[path = "commit.rs"]
mod commit;

use mypikpak_domain::{
    error::DomainError,
    session::AccountScope,
    transfers::{
        DownloadSourceToken, DownloadStream, FileIdentity, StagingFile, TransferId, TransferTask,
    },
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
};

use crate::transfers::{
    engine::core::WorkerReport,
    ports::{Clock, SegmentCheckpoint, SegmentedWriter, TransferFileSystem, TransferRemote},
    rate::RateLimiter,
    state::{SEGMENT_THRESHOLD_BYTES, SEGMENTS_PER_FILE},
};

use super::super::{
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

/// Outcome of a byte-transfer step: either the staged file is complete, or
/// the worker has already terminated (terminal report sent or aborted).
enum Step {
    Complete {
        bytes: u64,
        identity: Option<FileIdentity>,
    },
    Done,
}

/// Outcome of the segmented bootstrap (segment planning + seg-0 pre-open).
enum Bootstrap {
    /// Segments were planned and checkpointed; use the pre-opened seg-0 stream.
    Planned(DownloadStream),
    /// Provider returned a whole-file range; stream the file instead.
    Fallback(DownloadStream),
    /// TRF-D01: the stop signal interrupted opening; `bytes` are committed.
    Stopped(u64),
    /// Terminal report sent (or aborted); the worker must return.
    Aborted,
}

/// Classification of the seg-0 pre-open probe.
enum Probe {
    Planned(Vec<SegmentCheckpoint>, DownloadStream),
    Fallback(DownloadStream),
    /// TRF-D01: the stop signal interrupted the probe open.
    Stopped(u64),
    Aborted,
}

/// TRF-D01 outcome of a content-stream open raced against the worker's stop
/// signal: an open that never resolves must not hold the task in `Pausing`.
enum Opened {
    Ready(Result<DownloadStream, DomainError>),
    /// The stop signal won the race; `bytes` are already committed.
    Stopped(u64),
}

/// Per-run state threaded through the named worker steps.
struct Run {
    context: WorkerContext,
    id: TransferId,
    attempt: u64,
    account: AccountScope,
    staging: StagingFile,
    remote: Arc<dyn TransferRemote>,
    identity: String,
    total: u64,
    offset: u64,
    token: DownloadSourceToken,
}

pub(in crate::transfers) async fn run_worker(context: WorkerContext) {
    let Some(remote) = context.remote.clone() else {
        let _ = context.reports.send(WorkerReport::Failed {
            id: context.task.transfer_id.clone(),
            attempt: context.attempt,
            error: DomainError::UnsupportedCapability,
        });
        return;
    };
    let Some(staging) = context.task.staging.clone() else {
        let _ = context.reports.send(WorkerReport::Failed {
            id: context.task.transfer_id.clone(),
            attempt: context.attempt,
            error: DomainError::FileFailed,
        });
        return;
    };
    let mut identity = context.task.source_identity.clone();
    let mut total = context.task.total_bytes.unwrap_or(0);
    let offset = context.task.transferred_bytes;
    let resumable = offset > 0 || !context.segments.is_empty();
    let source =
        match resolve_valid_source(&context, &remote, &mut identity, &mut total, resumable).await {
            Ok(source) => source,
            Err(report) => {
                let _ = context.reports.send(report);
                return;
            }
        };
    let token = source.token.unwrap();
    let mut run = Run {
        id: context.task.transfer_id.clone(),
        attempt: context.attempt,
        account: context.task.account_scope.clone(),
        total,
        offset,
        identity,
        token,
        staging,
        remote,
        context,
    };
    let step = if run.total >= SEGMENT_THRESHOLD_BYTES {
        run.run_segmented().await
    } else {
        run.run_plain().await
    };
    if let Step::Complete { bytes, identity } = step {
        run.commit(bytes, identity).await;
    }
}

impl Run {
    /// Error classification for the segment legs: a TransferSourceMismatch
    /// surfacing from a running segment is a range mismatch, anything else
    /// is a plain failure.
    fn segment_fatal_report(&self, error: DomainError) -> WorkerReport {
        if error == DomainError::TransferSourceMismatch {
            WorkerReport::RangeMismatch {
                id: self.id.clone(),
                attempt: self.attempt,
            }
        } else {
            WorkerReport::Failed {
                id: self.id.clone(),
                attempt: self.attempt,
                error,
            }
        }
    }

    fn fail(&self, error: DomainError) -> Step {
        let _ = self.context.reports.send(WorkerReport::Failed {
            id: self.id.clone(),
            attempt: self.attempt,
            error,
        });
        Step::Done
    }

    fn finish(&self, result: Result<(u64, Option<FileIdentity>), Option<WorkerReport>>) -> Step {
        match result {
            Ok((bytes, identity)) => Step::Complete { bytes, identity },
            Err(Some(report)) => {
                let _ = self.context.reports.send(report);
                Step::Done
            }
            Err(None) => Step::Done,
        }
    }

    /// TRF-D01: open a content stream, raced against the stop signal. No bytes
    /// are written by an open, so whichever arm wins loses nothing.
    async fn open_raced(
        &mut self,
        token: &DownloadSourceToken,
        offset: u64,
        max_len: u64,
    ) -> Opened {
        let remote = Arc::clone(&self.remote);
        let account = self.account.clone();
        tokio::select! {
            opened = remote.open_stream(&account, token, offset, max_len) => Opened::Ready(opened),
            _ = self.context.stop.recv() => Opened::Stopped(self.offset),
        }
    }

    /// TRF-D01 stop leg for an interrupted open: report the committed bytes so
    /// the engine completes `Pausing → Paused` and releases the scheduler slot.
    fn report_stopped(&self, bytes: u64) -> Step {
        let _ = self.context.reports.send(WorkerReport::Stopped {
            id: self.id.clone(),
            attempt: self.attempt,
            bytes,
        });
        Step::Done
    }

    async fn run_segmented(&mut self) -> Step {
        let mut segments = self.context.segments.clone();
        let mut preopened = None;
        if segments.is_empty() {
            match self.bootstrap(&mut segments).await {
                Bootstrap::Aborted => return Step::Done,
                Bootstrap::Stopped(bytes) => return self.report_stopped(bytes),
                Bootstrap::Fallback(stream) => {
                    let result =
                        run_single_stream(&mut self.context, &self.staging, 0, self.total, stream)
                            .await;
                    return self.finish(result);
                }
                Bootstrap::Planned(stream) => preopened = Some(stream),
            }
        }
        let writer = match self
            .context
            .files
            .open_segmented(&self.staging.path, self.total)
            .await
        {
            Ok(writer) => writer,
            Err(error) => return self.fail(error),
        };
        self.execute_segments(writer, segments, preopened).await
    }

    /// Segment I/O: spawn the pending segments, then (control handling)
    /// arbitrate join results against stop-control until the set drains.
    async fn execute_segments(
        &mut self,
        writer: Arc<dyn SegmentedWriter>,
        segments: Vec<SegmentCheckpoint>,
        preopened: Option<DownloadStream>,
    ) -> Step {
        let initial_sum: u64 = segments.iter().map(|s| s.downloaded_bytes).sum();
        let total_transferred = Arc::new(AtomicU64::new(initial_sum));
        let (stop_tx, stop_rx) = watch::channel(false);
        let mut join_set =
            self.spawn_segments(&writer, segments, preopened, &stop_rx, &total_transferred);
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
                _ = self.context.stop.recv(), if !stopped => {
                    stopped = true;
                    let _ = stop_tx.send(true);
                }
            }
        }
        if let Some(error) = fatal_error {
            let _ = Arc::clone(&writer).close().await;
            let _ = self.context.reports.send(self.segment_fatal_report(error));
            return Step::Done;
        }
        if stopped {
            return self.finish_stopped(writer, total_transferred).await;
        }
        self.finalize_staged(writer, total_transferred).await
    }

    /// Fan out one `run_segment` task per unfinished segment, handing the
    /// pre-opened seg-0 stream to segment 0.
    fn spawn_segments(
        &self,
        writer: &Arc<dyn SegmentedWriter>,
        segments: Vec<SegmentCheckpoint>,
        mut preopened: Option<DownloadStream>,
        stop_rx: &watch::Receiver<bool>,
        total_transferred: &Arc<AtomicU64>,
    ) -> JoinSet<Result<(), DomainError>> {
        let mut join_set = JoinSet::new();
        for seg in segments {
            if seg.downloaded_bytes >= seg.end_offset - seg.start_offset {
                continue;
            }
            let segment_preopened = if seg.segment_index == 0 {
                preopened.take()
            } else {
                None
            };
            crate::shared::tasks::join_spawn(
                &mut join_set,
                run_segment(SegmentTaskParams {
                    id: self.id.clone(),
                    attempt: self.attempt,
                    account: self.account.clone(),
                    entry_id: self.context.task.source_entry_id.clone(),
                    identity: self.identity.clone(),
                    total: self.total,
                    token: self.token.clone(),
                    remote: Arc::clone(&self.remote),
                    writer: Arc::clone(writer),
                    rate: Arc::clone(&self.context.rate),
                    clock: Arc::clone(&self.context.clock),
                    connections: Arc::clone(&self.context.connections),
                    reports: self.context.reports.clone(),
                    total_transferred: Arc::clone(total_transferred),
                    stop: stop_rx.clone(),
                    segment: seg,
                    preopened: segment_preopened,
                }),
            );
        }
        join_set
    }

    /// Checkpoint leg for a stop request: sync and close the staged bytes,
    /// then report the stop (or a write failure).
    async fn finish_stopped(
        &mut self,
        writer: Arc<dyn SegmentedWriter>,
        total_transferred: Arc<AtomicU64>,
    ) -> Step {
        let synced = writer.sync_data().await;
        let closed = Arc::clone(&writer).close().await;
        let report = match synced.and(closed) {
            Ok(_) => WorkerReport::Stopped {
                id: self.id.clone(),
                attempt: self.attempt,
                bytes: total_transferred.load(Ordering::Acquire),
            },
            Err(error) => WorkerReport::Failed {
                id: self.id.clone(),
                attempt: self.attempt,
                error,
            },
        };
        let _ = self.context.reports.send(report);
        Step::Done
    }

    /// Terminal verification of the segmented leg: byte count, sync and
    /// close, yielding the staging identity for commit.
    async fn finalize_staged(
        &mut self,
        writer: Arc<dyn SegmentedWriter>,
        total_transferred: Arc<AtomicU64>,
    ) -> Step {
        let final_bytes = total_transferred.load(Ordering::Acquire);
        if final_bytes != self.total {
            let _ = Arc::clone(&writer).close().await;
            return self.fail(DomainError::FileFailed);
        }
        let staging_identity = match writer.sync_data().await {
            Ok(identity) => identity,
            Err(error) => {
                let _ = Arc::clone(&writer).close().await;
                return self.fail(error);
            }
        };
        if let Err(error) = Arc::clone(&writer).close().await {
            return self.fail(error);
        }
        Step::Complete {
            bytes: final_bytes,
            identity: staging_identity,
        }
    }

    /// Single-stream leg: open (with one expired-token refresh) and stream.
    async fn run_plain(&mut self) -> Step {
        let mut refreshed = false;
        let mut cur_token = self.token.clone();
        let stream = loop {
            let (offset, total) = (self.offset, self.total);
            let opened = match self.open_raced(&cur_token, offset, total - offset).await {
                Opened::Ready(result) => result,
                Opened::Stopped(bytes) => return self.report_stopped(bytes),
            };
            match opened {
                Ok(stream)
                    if stream.start == self.offset
                        && stream.end == self.total
                        && stream.total == self.total
                        && stream.identity == self.identity =>
                {
                    break stream;
                }
                Ok(_) => {
                    let _ = self.context.reports.send(WorkerReport::RangeMismatch {
                        id: self.id.clone(),
                        attempt: self.attempt,
                    });
                    return Step::Done;
                }
                Err(DomainError::TransferSourceExpired) if !refreshed => {
                    refreshed = true;
                    match resolve_valid_source(
                        &self.context,
                        &self.remote,
                        &mut self.identity,
                        &mut self.total,
                        self.offset > 0,
                    )
                    .await
                    {
                        Ok(src) => cur_token = src.token.unwrap(),
                        Err(report) => {
                            let _ = self.context.reports.send(report);
                            return Step::Done;
                        }
                    }
                }
                Err(error) => return self.fail(error),
            }
        };
        let result = run_single_stream(
            &mut self.context,
            &self.staging,
            self.offset,
            self.total,
            stream,
        )
        .await;
        self.finish(result)
    }

    /// Plan segments, pre-open seg-0 (detecting the whole-file fallback) and
    /// checkpoint the plan with the engine before segment I/O starts.
    async fn bootstrap(&mut self, segments: &mut Vec<SegmentCheckpoint>) -> Bootstrap {
        let planned = partition_segments(self.total, SEGMENTS_PER_FILE);
        let seg0_end = planned[0].end_offset;
        // TRF-D01: the permit wait precedes the probe open, so it is raced too.
        let connections = Arc::clone(&self.context.connections);
        let _permit = tokio::select! {
            permit = connections.acquire_owned() => permit,
            _ = self.context.stop.recv() => return Bootstrap::Stopped(self.offset),
        };
        let (planned, stream) = match self.probe_seg0(planned, seg0_end).await {
            Probe::Planned(planned, stream) => (planned, stream),
            Probe::Fallback(stream) => return Bootstrap::Fallback(stream),
            Probe::Stopped(bytes) => return Bootstrap::Stopped(bytes),
            Probe::Aborted => return Bootstrap::Aborted,
        };
        *segments = planned;
        let (reply, ack) = oneshot::channel();
        let _ = self
            .context
            .reports
            .send(WorkerReport::SegmentsInitialized {
                id: self.id.clone(),
                attempt: self.attempt,
                segments: segments.clone(),
                reply,
            });
        if !ack.await.unwrap_or(false) {
            return Bootstrap::Aborted;
        }
        Bootstrap::Planned(stream)
    }

    /// Probe the segment-0 range once, refreshing an expired source token at
    /// most once; classify the provider's answer.
    async fn probe_seg0(&mut self, planned: Vec<SegmentCheckpoint>, seg0_end: u64) -> Probe {
        let mut refreshed = false;
        let mut cur_token = self.token.clone();
        loop {
            let opened = match self.open_raced(&cur_token, 0, seg0_end).await {
                Opened::Ready(result) => result,
                Opened::Stopped(bytes) => return Probe::Stopped(bytes),
            };
            match opened {
                Ok(stream)
                    if stream.start == 0
                        && stream.end == self.total
                        && stream.total == self.total
                        && stream.identity == self.identity
                        && seg0_end < self.total =>
                {
                    return Probe::Fallback(stream);
                }
                Ok(stream)
                    if stream.start == 0
                        && stream.end == seg0_end
                        && stream.total == self.total
                        && stream.identity == self.identity =>
                {
                    return Probe::Planned(planned, stream);
                }
                Ok(_) => {
                    let _ = self.context.reports.send(WorkerReport::RangeMismatch {
                        id: self.id.clone(),
                        attempt: self.attempt,
                    });
                    return Probe::Aborted;
                }
                Err(DomainError::TransferSourceExpired) if !refreshed => {
                    refreshed = true;
                    match resolve_valid_source(
                        &self.context,
                        &self.remote,
                        &mut self.identity,
                        &mut self.total,
                        false,
                    )
                    .await
                    {
                        Ok(src) => cur_token = src.token.unwrap(),
                        Err(report) => {
                            let _ = self.context.reports.send(report);
                            return Probe::Aborted;
                        }
                    }
                }
                Err(error) => {
                    let _ = self.context.reports.send(WorkerReport::Failed {
                        id: self.id.clone(),
                        attempt: self.attempt,
                        error,
                    });
                    return Probe::Aborted;
                }
            }
        }
    }
}

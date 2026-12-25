use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use mypikpak_domain::{
    drive::EntryId, error::DomainError, session::AccountScope, transfers::TransferId,
};
use tokio::sync::{mpsc, watch};

use crate::transfers::{
    engine::core::WorkerReport,
    ports::{Clock, SegmentCheckpoint, SegmentedWriter, TransferRemote},
    rate::RateLimiter,
    state::{CHECKPOINT_INTERVAL_MS, MAX_CHUNK_BYTES, MAX_SEGMENT_RETRIES, WRITE_BUFFER_BYTES},
};

pub(super) fn partition_segments(total: u64, count: usize) -> Vec<SegmentCheckpoint> {
    let count = count.max(1) as u64;
    let base = total / count;
    let rem = total % count;
    let mut offset = 0_u64;
    let mut out = Vec::new();
    for index in 0..count {
        let len = base + u64::from(index < rem);
        if len == 0 {
            continue;
        }
        out.push(SegmentCheckpoint {
            segment_index: out.len() as u32,
            start_offset: offset,
            end_offset: offset + len,
            downloaded_bytes: 0,
        });
        offset += len;
    }
    out
}

pub(super) struct SegmentTaskParams {
    pub(super) id: TransferId,
    pub(super) attempt: u64,
    pub(super) account: AccountScope,
    pub(super) entry_id: EntryId,
    pub(super) identity: String,
    pub(super) total: u64,
    pub(super) token: mypikpak_domain::transfers::DownloadSourceToken,
    pub(super) remote: Arc<dyn TransferRemote>,
    pub(super) writer: Arc<dyn SegmentedWriter>,
    pub(super) rate: Arc<RateLimiter>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) connections: Arc<tokio::sync::Semaphore>,
    pub(super) reports: mpsc::UnboundedSender<WorkerReport>,
    pub(super) total_transferred: Arc<AtomicU64>,
    pub(super) stop: watch::Receiver<bool>,
    pub(super) segment: SegmentCheckpoint,
    pub(super) preopened: Option<mypikpak_domain::transfers::DownloadStream>,
}

pub(super) async fn run_segment(mut params: SegmentTaskParams) -> Result<(), DomainError> {
    let seg_len = params.segment.end_offset - params.segment.start_offset;
    let mut downloaded = params.segment.downloaded_bytes;
    let mut retries = 0_u32;
    while downloaded < seg_len {
        if *params.stop.borrow() {
            return Err(DomainError::Cancelled);
        }
        let seg_offset = params.segment.start_offset + downloaded;
        let remaining = seg_len - downloaded;
        let _permit = if params.preopened.is_some() {
            None
        } else {
            let permit = tokio::select! {
                res = Arc::clone(&params.connections).acquire_owned() => res.map_err(|_| DomainError::Cancelled)?,
                _ = params.stop.changed() => return Err(DomainError::Cancelled),
            };
            Some(permit)
        };
        let mut stream = if let Some(stream) = params.preopened.take() {
            stream
        } else {
            // TRF-D01: a stalled segment open must not outlive the stop signal,
            // so the open is raced against it before any byte is committed.
            let remote = Arc::clone(&params.remote);
            let account = params.account.clone();
            let token = params.token.clone();
            let opened = tokio::select! {
                opened = remote.open_stream(&account, &token, seg_offset, remaining) => opened,
                _ = params.stop.changed() => return Err(DomainError::Cancelled),
            };
            match opened {
                Ok(stream)
                    if stream.start == seg_offset
                        && stream.end == params.segment.end_offset
                        && stream.total == params.total
                        && stream.identity == params.identity =>
                {
                    stream
                }
                Ok(_) => return Err(DomainError::TransferSourceMismatch),
                Err(DomainError::TransferSourceExpired) if retries < MAX_SEGMENT_RETRIES => {
                    retries += 1;
                    let source = params
                        .remote
                        .resolve_source(&params.account, &params.entry_id)
                        .await?;
                    if source.identity != params.identity || source.size_bytes != Some(params.total)
                    {
                        return Err(DomainError::TransferSourceMismatch);
                    }
                    params.token = source.token.ok_or(DomainError::DriveInvalidResponse)?;
                    continue;
                }
                Err(error)
                    if retries < MAX_SEGMENT_RETRIES
                        && matches!(
                            error,
                            DomainError::NetworkFailed
                                | DomainError::RateLimited
                                | DomainError::RateLimitedFor(_)
                        ) =>
                {
                    retries += 1;
                    continue;
                }
                Err(error) => return Err(error),
            }
        };

        let mut write_offset = seg_offset;
        let mut buffer = Vec::with_capacity(WRITE_BUFFER_BYTES.min(remaining as usize + 1));
        let mut last_cp_ms = params.clock.now_ms();
        let mut stream_err: Option<DomainError> = None;

        while downloaded < seg_len {
            if *params.stop.borrow() {
                break;
            }
            let want = MAX_CHUNK_BYTES.min(seg_len - downloaded);
            let grant = tokio::select! {
                grant = params.rate.acquire(want) => grant,
                _ = params.stop.changed() => break,
            };
            let chunk = tokio::select! {
                chunk = stream.chunks.next_chunk(grant) => chunk,
                _ = params.stop.changed() => break,
            };
            match chunk {
                Ok(Some(bytes)) if !bytes.is_empty() && bytes.len() as u64 <= grant => {
                    let len = bytes.len() as u64;
                    buffer.extend_from_slice(&bytes);
                    downloaded += len;
                    let total_now = params.total_transferred.fetch_add(len, Ordering::AcqRel) + len;
                    let now = params.clock.now_ms();
                    let should_flush = buffer.len() >= WRITE_BUFFER_BYTES || downloaded == seg_len;
                    if should_flush || now.saturating_sub(last_cp_ms) >= CHECKPOINT_INTERVAL_MS {
                        params.writer.write_at(write_offset, &buffer).await?;
                        write_offset += buffer.len() as u64;
                        buffer.clear();
                        let _ = params.reports.send(WorkerReport::SegmentCheckpoint {
                            id: params.id.clone(),
                            attempt: params.attempt,
                            segment_index: params.segment.segment_index,
                            downloaded_bytes: downloaded,
                            total_bytes: total_now,
                        });
                        last_cp_ms = now;
                    }
                }
                Ok(_) => {
                    stream_err = Some(DomainError::NetworkFailed);
                    break;
                }
                Err(error) => {
                    stream_err = Some(error);
                    break;
                }
            }
        }
        if !buffer.is_empty() {
            params.writer.write_at(write_offset, &buffer).await?;
            buffer.clear();
            let total_now = params.total_transferred.load(Ordering::Acquire);
            let _ = params.reports.send(WorkerReport::SegmentCheckpoint {
                id: params.id.clone(),
                attempt: params.attempt,
                segment_index: params.segment.segment_index,
                downloaded_bytes: downloaded,
                total_bytes: total_now,
            });
        }
        if *params.stop.borrow() {
            return Err(DomainError::Cancelled);
        }
        if let Some(error) = stream_err {
            if retries < MAX_SEGMENT_RETRIES
                && matches!(
                    error,
                    DomainError::NetworkFailed
                        | DomainError::RateLimited
                        | DomainError::RateLimitedFor(_)
                        | DomainError::TransferSourceExpired
                )
            {
                retries += 1;
                continue;
            }
            return Err(error);
        }
    }
    Ok(())
}

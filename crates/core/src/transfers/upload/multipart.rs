use std::{
    collections::{BTreeMap, VecDeque},
    future::Future,
    pin::Pin,
    sync::Arc,
    task::Poll,
    time::Duration,
};

use bytes::Bytes;
use mypikpak_domain::{
    error::DomainError, http::HttpClass, retry::RetryPolicy, transfers::UploadReceipt,
};
use tokio::sync::{OwnedSemaphorePermit, oneshot};

use super::{
    pace::UploadPace,
    ports::{MultipartDonePart, UploadAssembly, UploadWrite},
    runner::{UploadFence, UploadWorker, validate_receipt},
};
use crate::transfers::{
    engine::core::WorkerReport,
    rate::RateLimiter,
    state::{
        MAX_CHUNK_BYTES, MAX_GLOBAL_UPLOAD_IN_FLIGHT_BYTES, MAX_UPLOAD_PART_PARALLELISM,
        OSS_PART_MAX_BYTES, UPLOAD_PART_MAX_RETRIES, transient_upload_error,
    },
};

use crate::limits::MAX_SESSION_RESTARTS;
/// TRF-U05 (b): upload parts back off 1/2/4/8/16 s (capped), not 100 ms.
use crate::limits::PART_RETRY_BASE_MS;
use crate::limits::PART_RETRY_CAP_MS;

/// TRF-U08: per-file part parallelism follows the official `getParallel`:
/// 5 up to 1 MiB parts, 3 up to 3 MiB parts, else 1.
pub fn part_parallelism(part_bytes: usize) -> usize {
    const MIB: usize = 1024 * 1024;
    if part_bytes <= MIB {
        MAX_UPLOAD_PART_PARALLELISM
    } else if part_bytes <= 3 * MIB {
        3
    } else {
        1
    }
}

fn part_span(size: u64, part_bytes: usize, part_number: u32) -> (u64, usize) {
    let offset = (u64::from(part_number - 1)) * (part_bytes as u64);
    let len = (size - offset).min(part_bytes as u64) as usize;
    (offset, len)
}

async fn next_any<T>(futs: &mut Vec<Pin<Box<dyn Future<Output = T> + Send + '_>>>) -> Option<T> {
    if futs.is_empty() {
        return None;
    }
    std::future::poll_fn(|cx| {
        for (idx, fut) in futs.iter_mut().enumerate() {
            if let Poll::Ready(res) = fut.as_mut().poll(cx) {
                drop(futs.swap_remove(idx));
                return Poll::Ready(Some(res));
            }
        }
        Poll::Pending
    })
    .await
}

impl UploadWorker {
    pub(super) async fn acquire_rate(&mut self, bytes: u64) -> Result<(), DomainError> {
        let mut remaining = bytes;
        while remaining > 0 {
            self.check_stop()?;
            let want = remaining.min(MAX_CHUNK_BYTES);
            let stop = Arc::clone(&self.stop);
            let grant = tokio::select! {
                grant = self.rate.acquire(want) => grant,
                _ = async move { stop.lock().await.recv().await } => {
                    return Err(DomainError::Cancelled);
                }
            };
            remaining = remaining.saturating_sub(grant);
        }
        Ok(())
    }

    pub(super) async fn run_parallel_multipart(
        &mut self,
        write: &UploadWrite<'_>,
        part_bytes: usize,
    ) -> Result<UploadReceipt, DomainError> {
        if part_bytes == 0 || part_bytes as u64 > OSS_PART_MAX_BYTES || write.size == 0 {
            return Err(DomainError::DriveInvalidResponse);
        }
        let account = &self.record.account.clone();
        let remote = self.assembly.remote.clone();
        let total_parts = write.size.div_ceil(part_bytes as u64);
        let total_parts_u32 =
            u32::try_from(total_parts).map_err(|_| DomainError::UploadLimitExceeded)?;

        for session_attempt in 0..=MAX_SESSION_RESTARTS {
            self.check_stop()?;
            let session_info = self
                .fence
                .call("transfer.upload.put", remote.init_multipart(account, write))
                .await?;
            self.persist_multipart_session(
                session_info.upload_id.clone(),
                session_info.remote_file_id.clone(),
                part_bytes,
            )
            .await?;

            let mut done_map: BTreeMap<u32, MultipartDonePart> = BTreeMap::new();
            let mut done_bytes = 0_u64;
            if let Some(cp) = self.multipart_checkpoint.as_ref()
                && cp.part_bytes == part_bytes
            {
                for part in &cp.done_parts {
                    if part.part_number >= 1 && part.part_number <= total_parts_u32 {
                        let (_, len) = part_span(write.size, part_bytes, part.part_number);
                        if done_map.insert(part.part_number, part.clone()).is_none() {
                            done_bytes += len as u64;
                        }
                    }
                }
            }
            let mut pending: VecDeque<u32> = (1..=total_parts_u32)
                .filter(|part_number| !done_map.contains_key(part_number))
                .collect();

            let parallelism = part_parallelism(part_bytes);
            let mut restart_session = false;
            let part_ctx = PartContext {
                source_path: &self.record.source,
                fingerprint: &self.record.fingerprint,
                assembly: &self.assembly,
                fence: &self.fence,
                upload_connections: &self.upload_connections,
                upload_byte_budget: &self.upload_byte_budget,
                rate: &self.rate,
                pace: &self.pace,
            };
            {
                type PartFut<'a> = Pin<
                    Box<dyn Future<Output = Result<MultipartDonePart, DomainError>> + Send + 'a>,
                >;
                let mut in_flight: Vec<PartFut<'_>> = Vec::with_capacity(parallelism);
                while !pending.is_empty() || !in_flight.is_empty() {
                    while in_flight.len() < parallelism
                        && let Some(part_number) = pending.pop_front()
                    {
                        let (offset, len) = part_span(write.size, part_bytes, part_number);
                        in_flight.push(Box::pin(upload_one_part(
                            part_ctx,
                            account,
                            write,
                            &session_info.session,
                            part_number,
                            offset,
                            len,
                        )));
                    }
                    let stop = Arc::clone(&self.stop);
                    let outcome = tokio::select! {
                        next = next_any(&mut in_flight) => next,
                        _ = async move { stop.lock().await.recv().await } => {
                            drop(in_flight);
                            return Err(DomainError::Cancelled);
                        }
                    };
                    match outcome {
                        Some(Ok(done)) => {
                            let (_, len) = part_span(write.size, part_bytes, done.part_number);
                            if done_map.insert(done.part_number, done.clone()).is_none() {
                                done_bytes += len as u64;
                            }
                            let _ = self.reports.send(WorkerReport::UploadMultipartPartDone {
                                id: self.record.transfer_id.clone(),
                                attempt: self.record.attempt,
                                part_number: done.part_number,
                                etag: done.etag,
                                total_transferred_bytes: done_bytes,
                            });
                        }
                        Some(Err(DomainError::CheckpointRejected))
                            if session_attempt < MAX_SESSION_RESTARTS =>
                        {
                            drop(in_flight);
                            restart_session = true;
                            break;
                        }
                        Some(Err(error)) => {
                            drop(in_flight);
                            return Err(error);
                        }
                        None => break,
                    }
                }
            }

            if restart_session {
                self.restart_multipart_session(account, write, &session_info.session)
                    .await?;
                continue;
            }

            self.check_stop()?;
            self.fence
                .capability
                .require_enabled("transfer.upload.complete")?;
            let ordered: Vec<MultipartDonePart> = done_map.into_values().collect();
            match self
                .fence
                .call(
                    "transfer.upload.complete",
                    remote.complete_multipart(account, write, &session_info.session, &ordered),
                )
                .await
            {
                Ok(receipt) => return validate_receipt(receipt),
                Err(DomainError::CheckpointRejected) if session_attempt < MAX_SESSION_RESTARTS => {
                    self.restart_multipart_session(account, write, &session_info.session)
                        .await?;
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
        Err(DomainError::CheckpointRejected)
    }

    async fn persist_multipart_session(
        &self,
        upload_id: String,
        remote_file_id: String,
        part_bytes: usize,
    ) -> Result<(), DomainError> {
        let (reply, ack) = oneshot::channel();
        self.reports
            .send(WorkerReport::UploadMultipartSession {
                id: self.record.transfer_id.clone(),
                attempt: self.record.attempt,
                upload_id,
                remote_file_id,
                part_bytes,
                reply,
            })
            .map_err(|_| DomainError::Cancelled)?;
        if ack.await != Ok(true) {
            return Err(DomainError::Cancelled);
        }
        Ok(())
    }

    async fn restart_multipart_session(
        &mut self,
        account: &mypikpak_domain::session::AccountScope,
        write: &UploadWrite<'_>,
        session_handle: &str,
    ) -> Result<(), DomainError> {
        let _ = self
            .assembly
            .remote
            .abort_multipart(account, write, session_handle)
            .await;
        self.multipart_checkpoint = None;
        let (reply, ack) = oneshot::channel();
        let _ = self.reports.send(WorkerReport::UploadMultipartClear {
            id: self.record.transfer_id.clone(),
            attempt: self.record.attempt,
            reply,
        });
        let _ = ack.await;
        // The burned session means this probe is a create write again.
        self.probe_create(account, write).await?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct PartContext<'a> {
    source_path: &'a mypikpak_domain::transfers::PrivatePath,
    fingerprint: &'a mypikpak_domain::transfers::SourceFingerprint,
    assembly: &'a UploadAssembly,
    fence: &'a UploadFence,
    upload_connections: &'a Arc<tokio::sync::Semaphore>,
    upload_byte_budget: &'a Arc<tokio::sync::Semaphore>,
    rate: &'a Arc<RateLimiter>,
    pace: &'a UploadPace,
}

async fn verify_source(ctx: PartContext<'_>) -> Result<(), DomainError> {
    let now = ctx.assembly.source.fingerprint(ctx.source_path).await?;
    if now.size_bytes != ctx.fingerprint.size_bytes
        || now.modified_at_unix_ms != ctx.fingerprint.modified_at_unix_ms
        || now.identity != ctx.fingerprint.identity
    {
        return Err(DomainError::SourceChanged);
    }
    ctx.fence.check()
}

async fn upload_one_part(
    ctx: PartContext<'_>,
    account: &mypikpak_domain::session::AccountScope,
    write: &UploadWrite<'_>,
    session_handle: &str,
    part_number: u32,
    offset: u64,
    len: usize,
) -> Result<MultipartDonePart, DomainError> {
    ctx.fence.check()?;
    let connections = Arc::clone(ctx.upload_connections);
    let byte_budget = Arc::clone(ctx.upload_byte_budget);
    let budget_bytes = len.min(MAX_GLOBAL_UPLOAD_IN_FLIGHT_BYTES) as u32;
    let conn_permit = connections
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| DomainError::Cancelled)?;
    let byte_permit = byte_budget
        .clone()
        .acquire_many_owned(budget_bytes)
        .await
        .map_err(|_| DomainError::Cancelled)?;
    let permits: Arc<std::sync::Mutex<Option<(OwnedSemaphorePermit, OwnedSemaphorePermit)>>> =
        Arc::new(std::sync::Mutex::new(Some((conn_permit, byte_permit))));

    let mut remaining = len as u64;
    while remaining > 0 {
        ctx.fence.check()?;
        let want = remaining.min(MAX_CHUNK_BYTES);
        let grant = ctx.rate.acquire(want).await;
        remaining = remaining.saturating_sub(grant);
    }

    verify_source(ctx).await?;
    let raw = ctx
        .assembly
        .source
        .read(ctx.source_path, offset, len)
        .await?;
    verify_source(ctx).await?;
    if raw.len() != len {
        return Err(DomainError::SourceChanged);
    }
    let bytes = Bytes::from(raw);

    struct ReleasingSleeper {
        permits: Arc<std::sync::Mutex<Option<(OwnedSemaphorePermit, OwnedSemaphorePermit)>>>,
    }

    impl crate::shared::retry::Sleeper for ReleasingSleeper {
        // reuse-ignore: Sleeper::sleep trait impl for ReleasingSleeper (trait method names necessarily collide)
        fn sleep<'a>(&'a self, backoff_ms: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            Box::pin(async move {
                // TRF-U05 (b): release the connection and byte permits for the
                // sleep, then the next attempt re-acquires them after its fence.
                drop(crate::shared::sync::lock(&self.permits).take());
                let started = crate::shared::clock::monotonic_now();
                crate::shared::retry::sleep_for(Duration::from_millis(backoff_ms)).await;
                super::diag::record_upload_wait_ms(
                    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                );
            })
        }
    }

    let retry_policy = RetryPolicy {
        max_attempts: UPLOAD_PART_MAX_RETRIES + 1,
        initial_delay_ms: PART_RETRY_BASE_MS,
        max_delay_ms: PART_RETRY_CAP_MS,
        multiplier_x10: 20,
        jitter: false,
        honor_retry_after: false,
    };
    struct PartRetry<'a> {
        ctx: PartContext<'a>,
        account: &'a mypikpak_domain::session::AccountScope,
        write: &'a UploadWrite<'a>,
        session_handle: &'a str,
        part_number: u32,
        bytes: Bytes,
        connections: Arc<tokio::sync::Semaphore>,
        byte_budget: Arc<tokio::sync::Semaphore>,
        budget_bytes: u32,
        permits: Arc<std::sync::Mutex<Option<(OwnedSemaphorePermit, OwnedSemaphorePermit)>>>,
    }

    let sleeper = ReleasingSleeper {
        permits: Arc::clone(&permits),
    };
    let mut retry = PartRetry {
        ctx,
        account,
        write,
        session_handle,
        part_number,
        bytes,
        connections,
        byte_budget,
        budget_bytes,
        permits,
    };
    crate::shared::retry::run_retry(
        &retry_policy,
        false,
        &sleeper,
        &mut retry,
        |state: &mut PartRetry<'_>| {
            let ctx = state.ctx;
            let account = state.account;
            let write = state.write;
            let session_handle = state.session_handle;
            let part_number = state.part_number;
            let bytes = state.bytes.clone();
            let connections = Arc::clone(&state.connections);
            let byte_budget = Arc::clone(&state.byte_budget);
            let budget_bytes = state.budget_bytes;
            let permits = Arc::clone(&state.permits);
            Box::pin(async move {
                ctx.fence.check()?;
                ctx.pace.check(write.operation)?;
                if crate::shared::sync::lock(&permits).is_none() {
                    let conn = connections
                        .clone()
                        .acquire_owned()
                        .await
                        .map_err(|_| DomainError::Cancelled)?;
                    let byte = byte_budget
                        .clone()
                        .acquire_many_owned(budget_bytes)
                        .await
                        .map_err(|_| DomainError::Cancelled)?;
                    *crate::shared::sync::lock(&permits) = Some((conn, byte));
                }
                ctx.fence
                    .call(
                        "transfer.upload.put",
                        ctx.assembly.remote.put_multipart_part(
                            account,
                            write,
                            session_handle,
                            part_number,
                            bytes,
                        ),
                    )
                    .await
            })
        },
        |error| {
            // LUP-B23/B24: a closed gate ends the run; the parts are kept.
            if transient_upload_error(error) && ctx.pace.check(write.operation).is_ok() {
                HttpClass::Retryable {
                    retry_after_ms: None,
                }
            } else {
                HttpClass::InvalidInput
            }
        },
    )
    .await
}

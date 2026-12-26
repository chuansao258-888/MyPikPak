use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use mypikpak_domain::{
    error::DomainError,
    http::HttpClass,
    retry::RetryPolicy,
    session::AccountScope,
    transfers::{UploadReceipt, UploadTaskRecord},
};
use tokio::sync::{Semaphore, mpsc, oneshot};

use super::admission::{target_label, validate_target};
use super::pace::UploadPace;
use super::ports::{
    UPLOAD_RESULT_OPERATION, UploadAssembly, UploadCheckpoint, UploadMultipartCheckpoint,
    UploadPart, UploadPlan, UploadResult, UploadTarget, UploadWrite,
};
use crate::{
    capability::CapabilityService,
    session::SessionService,
    transfers::{
        engine::core::WorkerReport,
        ports::TransferFuture,
        rate::RateLimiter,
        state::{
            OSS_PART_MAX_BYTES, UPLOAD_RETRY_BACKOFF_MS, sanitize_segment, transient_upload_error,
            valid_key,
        },
    },
};

pub(in crate::transfers) enum WorkerOutcome {
    Completed(UploadReceipt),
    Stopped,
    Failed(DomainError),
    SourceUnavailable,
}

#[derive(Clone)]
pub(super) struct UploadFence {
    pub(super) session: Arc<SessionService>,
    pub(super) capability: Arc<CapabilityService>,
    pub(super) expected: String,
    pub(super) epoch: u64,
}

impl UploadFence {
    pub(super) async fn call<T>(
        &self,
        operation: &str,
        future: TransferFuture<'_, T>,
    ) -> Result<T, DomainError> {
        self.check()?;
        self.capability.require_enabled(operation)?;
        let result = future.await;
        self.check()?;
        result
    }

    pub(super) fn check(&self) -> Result<(), DomainError> {
        self.session
            .with_committed_account(&self.expected, Some(self.epoch), |_, _| Ok(()))
    }
}

pub(super) struct UploadWorker {
    pub(super) record: UploadTaskRecord,
    pub(super) assembly: UploadAssembly,
    pub(super) fence: UploadFence,
    pub(super) reports: mpsc::UnboundedSender<WorkerReport>,
    pub(super) stop: Arc<tokio::sync::Mutex<mpsc::Receiver<()>>>,
    pub(super) checkpoint: Option<UploadCheckpoint>,
    pub(super) multipart_checkpoint: Option<UploadMultipartCheckpoint>,
    pub(super) upload_connections: Arc<Semaphore>,
    pub(super) upload_byte_budget: Arc<Semaphore>,
    pub(super) rate: Arc<RateLimiter>,
    pub(super) pace: Arc<UploadPace>,
}

impl UploadWorker {
    pub(super) async fn run(mut self) {
        let status = match self.execute().await {
            Ok(receipt) => WorkerOutcome::Completed(receipt),
            Err(DomainError::Cancelled) => WorkerOutcome::Stopped,
            Err(DomainError::SourceUnreadable) if self.record.needs_reprobe => {
                WorkerOutcome::SourceUnavailable
            }
            Err(error) => WorkerOutcome::Failed(error),
        };
        let _ = self.reports.send(WorkerReport::UploadSettled {
            id: self.record.transfer_id,
            attempt: self.record.attempt,
            status,
        });
    }

    async fn execute(&mut self) -> Result<UploadReceipt, DomainError> {
        // Clone the immutable inputs so stop/checkpoint state stays independently mutable.
        let record = self.record.clone();
        let remote = self.assembly.remote.clone();
        let source = self.assembly.source.clone();
        self.check_stop()?;
        self.verify().await?;
        // LUP-B18: a job file sends no per-file target-label read; the job
        // row already carries the label.
        if !super::folder_jobs::feeder::is_job_task(&record)
            && let Some(target) = record.target.as_ref()
        {
            if let Some(read) = remote.upload_target_entry(&record.operation, target) {
                let entry = self.fence.call(crate::drive::GET_OPERATION, read).await?;
                validate_target(&entry)?;
            } else {
                target_label(&self.assembly.drive, &self.fence.expected, Some(target))
                    .await
                    .inspect_err(|error| self.note_read(*error))?;
            }
        }
        self.check_stop()?;
        let cancel = Arc::new(AtomicBool::new(false));
        let reports = self.reports.clone();
        let id = record.transfer_id.clone();
        let attempt = record.attempt;
        let on_progress: Arc<dyn Fn(u64) + Send + Sync> = Arc::new(move |bytes| {
            let _ = reports.send(WorkerReport::HashProgress {
                id: id.clone(),
                attempt,
                bytes: Some(bytes),
            });
        });
        let _ = self.reports.send(self.hash_report(Some(0)));
        let mut hash_fut =
            source.hash_with_control(&record.source, Arc::clone(&cancel), on_progress);
        let stop = Arc::clone(&self.stop);
        let hash = tokio::select! {
            res = &mut hash_fut => res?,
            _ = async move { stop.lock().await.recv().await } => {
                cancel.store(true, Ordering::Release);
                let _ = hash_fut.await;
                return Err(DomainError::Cancelled);
            }
        };
        // TRF-U03: the hashing phase is over; the row shows confirmed bytes.
        let _ = self.reports.send(self.hash_report(None));
        self.verify().await?;
        let target = UploadTarget {
            folder: record.target,
            folder_group: format!("{}\u{1f}{}", record.request_id, record.grant_id.0),
            relative_dir: record.relative_dir,
            name: record.name,
        };
        let write = UploadWrite {
            operation: &record.operation,
            target: &target,
            size: record.fingerprint.size_bytes,
            hash: &hash,
        };
        let account = &record.account;
        let unreferenced_create = record.create_issued
            && record.remote_file_id.is_none()
            && record.remote_task_id.is_none();
        if unreferenced_create
            && !remote.has_live_session(account, &record.operation)
            && let Some(receipt) = self.resolve_previous_attempt(account, &write).await?
        {
            self.note_already_on_server();
            return Ok(receipt);
        }
        let plan = if let Some(checkpoint) = &self.checkpoint {
            UploadPlan::Parts {
                part_bytes: checkpoint.part_bytes,
            }
        } else if let Some(mp_cp) = &self.multipart_checkpoint
            && remote.supports_parallel_parts()
        {
            match self
                .fence
                .call(
                    "transfer.upload.probe",
                    remote.resume_multipart(account, &write, mp_cp),
                )
                .await
            {
                Ok(plan) => {
                    self.store_remote_refs(account).await?;
                    plan
                }
                Err(DomainError::CheckpointRejected) => {
                    self.multipart_checkpoint = None;
                    self.probe_create(account, &write).await?
                }
                Err(error) => return Err(error),
            }
        } else {
            if record.needs_reprobe || unreferenced_create {
                if remote.has_live_session(account, &record.operation) {
                    // PV-26: a live in-memory session still answers for the
                    // previous attempt, and its probe is not a write.
                    match self
                        .fence
                        .call(
                            UPLOAD_RESULT_OPERATION,
                            remote.get_upload_result(account, &record.operation),
                        )
                        .await?
                    {
                        UploadResult::Confirmed(receipt) => return validate_receipt(receipt),
                        UploadResult::Unknown => return Err(DomainError::OutcomeUnknown),
                        UploadResult::Failed { .. } | UploadResult::Absent => {}
                    }
                } else if !unreferenced_create
                    && let Some(receipt) = self.resolve_previous_attempt(account, &write).await?
                {
                    self.note_already_on_server();
                    return Ok(receipt);
                }
            }
            self.probe_create(account, &write).await?
        };
        self.check_stop()?;
        match plan {
            UploadPlan::InstantHit => self.commit_instant_receipt(account, &write).await,
            UploadPlan::Whole => self.run_whole(account, &write).await,
            UploadPlan::Parts { part_bytes } => self.run_parts(account, &write, part_bytes).await,
        }
    }

    async fn commit_instant_receipt(
        &mut self,
        account: &AccountScope,
        write: &UploadWrite<'_>,
    ) -> Result<UploadReceipt, DomainError> {
        let remote = self.assembly.remote.clone();
        self.verify().await?;
        self.check_stop()?;
        let receipt = validate_receipt(
            self.fence
                .call(
                    "transfer.upload.complete",
                    remote.commit_instant(account, write),
                )
                .await?,
        )?;
        self.note_already_on_server();
        Ok(receipt)
    }

    fn note_already_on_server(&self) {
        let _ = self.reports.send(WorkerReport::UploadAlreadyThere {
            id: self.record.transfer_id.clone(),
            attempt: self.record.attempt,
        });
    }

    /// TRF-U05 (a)/(g): single-PUT upload retried in-worker on transient
    /// failures (1/2/4/8 s). A re-PUT is only reached after the provider
    /// failed to confirm a landed upload via its task query; a burned (403)
    /// session gets exactly one fresh probe per run.
    async fn run_whole(
        &mut self,
        account: &AccountScope,
        write: &UploadWrite<'_>,
    ) -> Result<UploadReceipt, DomainError> {
        let remote = self.assembly.remote.clone();
        let len = usize::try_from(write.size).map_err(|_| DomainError::UploadLimitExceeded)?;
        if len > 8 * 1024 * 1024 {
            return Err(DomainError::DriveInvalidResponse);
        }
        let bytes = self.read_checked(0, len).await?;
        self.fence
            .capability
            .require_enabled("transfer.upload.put")?;
        let mut reprobed = false;
        loop {
            let retry_policy = RetryPolicy {
                max_attempts: UPLOAD_RETRY_BACKOFF_MS.len() as u32 + 1,
                initial_delay_ms: UPLOAD_RETRY_BACKOFF_MS[0],
                max_delay_ms: UPLOAD_RETRY_BACKOFF_MS[UPLOAD_RETRY_BACKOFF_MS.len() - 1],
                multiplier_x10: 20,
                jitter: false,
                honor_retry_after: false,
            };
            let interrupted = Arc::new(AtomicBool::new(false));
            let sleeper = StopSleeper {
                stop: Arc::clone(&self.stop),
                interrupted: Arc::clone(&interrupted),
                fence: self.fence.clone(),
            };
            struct WholeRetry<'a, 'w> {
                worker: &'a mut UploadWorker,
                remote: Arc<dyn super::ports::UploadRemote>,
                account: &'a AccountScope,
                write: &'a UploadWrite<'w>,
                bytes: Vec<u8>,
                len: usize,
                interrupted: Arc<AtomicBool>,
            }

            let pace = Arc::clone(&self.pace);
            let mut retry = WholeRetry {
                worker: self,
                remote: remote.clone(),
                account,
                write,
                bytes: bytes.clone(),
                len,
                interrupted: Arc::clone(&interrupted),
            };
            let result = crate::shared::retry::run_retry(
                &retry_policy,
                false,
                &sleeper,
                &mut retry,
                |state: &mut WholeRetry<'_, '_>| {
                    let remote = state.remote.clone();
                    let account = state.account;
                    let write = state.write;
                    let bytes = state.bytes.clone();
                    let len = state.len;
                    let interrupted = Arc::clone(&state.interrupted);
                    let worker = &mut *state.worker;
                    Box::pin(async move {
                        if interrupted.load(Ordering::SeqCst) {
                            return Err(DomainError::Cancelled);
                        }
                        worker.check_stop()?;
                        worker.pace.check(write.operation)?;
                        worker.acquire_rate(len as u64).await?;
                        worker
                            .fence
                            .call(
                                "transfer.upload.complete",
                                remote.upload_whole(account, write, bytes),
                            )
                            .await
                    })
                },
                |error| {
                    // LUP-B23/B24: a closed gate ends the run, the file goes
                    // back to the queue.
                    if transient_upload_error(error) && pace.check(write.operation).is_ok() {
                        HttpClass::Retryable {
                            retry_after_ms: None,
                        }
                    } else {
                        HttpClass::InvalidInput
                    }
                },
            )
            .await;
            match result {
                Ok(receipt) => return validate_receipt(receipt),
                // TRF-U06 (I-06): `drive_timeout` is transient for uploads; a
                // whole PUT that still timed out after the backoff budget is
                // reported as the retryable network failure.
                Err(error) if transient_upload_error(&error) => {
                    return Err(if error == DomainError::DriveTimeout {
                        DomainError::NetworkFailed
                    } else {
                        error
                    });
                }
                Err(DomainError::CheckpointRejected) if !reprobed => {
                    reprobed = true;
                    match self.probe_create(account, write).await? {
                        UploadPlan::Whole => continue,
                        UploadPlan::InstantHit => {
                            return self.commit_instant_receipt(account, write).await;
                        }
                        UploadPlan::Parts { part_bytes } => {
                            return self.run_parts(account, write, part_bytes).await;
                        }
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn run_parts(
        &mut self,
        account: &AccountScope,
        write: &UploadWrite<'_>,
        part_bytes: usize,
    ) -> Result<UploadReceipt, DomainError> {
        let remote = self.assembly.remote.clone();
        if part_bytes == 0 || part_bytes as u64 > OSS_PART_MAX_BYTES || write.size == 0 {
            return Err(DomainError::DriveInvalidResponse);
        }
        if remote.supports_parallel_parts() {
            return self.run_parallel_multipart(write, part_bytes).await;
        }
        let mut offset = self
            .checkpoint
            .as_ref()
            .map_or(0, |value| value.next_offset);
        while offset < write.size {
            let len = (write.size - offset).min(part_bytes as u64) as usize;
            self.acquire_rate(len as u64).await?;
            let bytes = self.read_checked(offset, len).await?;
            let end = offset + len as u64;
            if end == write.size {
                self.fence
                    .capability
                    .require_enabled("transfer.upload.complete")?;
            }
            let part_number = u32::try_from(offset / (part_bytes as u64) + 1)
                .map_err(|_| DomainError::UploadLimitExceeded)?;
            let part = UploadPart {
                offset,
                bytes: Bytes::from(bytes),
                last: end == write.size,
                session: self.checkpoint.as_ref().map(|item| item.session.as_str()),
                part_number: Some(part_number),
            };
            let (session, next_offset, receipt) = self
                .fence
                .call(
                    "transfer.upload.put",
                    remote.upload_part(account, write, part),
                )
                .await?;
            if end == write.size {
                return validate_receipt(receipt.ok_or(DomainError::OutcomeUnknown)?);
            }
            if end != next_offset || session.is_empty() || receipt.is_some() {
                return Err(DomainError::CheckpointRejected);
            }
            let checkpoint = UploadCheckpoint {
                next_offset,
                session,
                part_bytes,
            };
            let (reply, ack) = oneshot::channel();
            self.reports
                .send(WorkerReport::UploadCheckpoint {
                    id: self.record.transfer_id.clone(),
                    attempt: self.record.attempt,
                    checkpoint: checkpoint.clone(),
                    reply,
                })
                .map_err(|_| DomainError::Cancelled)?;
            if ack.await != Ok(true) {
                return Err(DomainError::Cancelled);
            }
            self.checkpoint = Some(checkpoint);
            offset = next_offset;
        }
        Err(DomainError::CheckpointRejected)
    }

    pub(super) fn check_stop(&mut self) -> Result<(), DomainError> {
        self.fence.check()?;
        if self
            .stop
            .try_lock()
            .is_ok_and(|mut stop| stop.try_recv().is_ok())
        {
            return Err(DomainError::Cancelled);
        }
        Ok(())
    }
}

struct StopSleeper {
    stop: Arc<tokio::sync::Mutex<mpsc::Receiver<()>>>,
    interrupted: Arc<AtomicBool>,
    fence: UploadFence,
}

impl crate::shared::retry::Sleeper for StopSleeper {
    // reuse-ignore: Sleeper::sleep trait impl for StopSleeper (fence + stop check before backoff, R5 F5)
    fn sleep<'a>(&'a self, wait: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            // Legacy arm ordering: fence and stop are checked before the
            // backoff sleep. A failed fence lets the next attempt surface
            // SessionChanged immediately without waiting out the delay.
            if self.fence.check().is_err() {
                return;
            }
            let mut stop = self.stop.lock().await;
            if stop.try_recv().is_ok() {
                self.interrupted.store(true, Ordering::SeqCst);
                return;
            }
            let started = crate::shared::clock::monotonic_now();
            tokio::select! {
                _ = crate::shared::retry::sleep_for(Duration::from_millis(wait)) => {}
                _ = stop.recv() => {
                    self.interrupted.store(true, Ordering::SeqCst);
                }
            }
            super::diag::record_upload_wait_ms(
                u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        })
    }
}

pub(super) fn validate_receipt(receipt: UploadReceipt) -> Result<UploadReceipt, DomainError> {
    if !valid_key(&receipt.remote_entry_id.0)
        || sanitize_segment(&receipt.final_name).as_deref() != Some(receipt.final_name.as_str())
    {
        return Err(DomainError::OutcomeUnknown);
    }
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{AdapterKind, CapabilityService};
    use crate::session::{
        LOGIN_OPERATION, LogoutInput, SessionService,
        test_support::{StubAuth as TestAuth, StubCredentialStore},
    };
    use crate::shared::retry::Sleeper;

    fn capability() -> Arc<CapabilityService> {
        Arc::new(
            CapabilityService::new(
                include_str!("../../../../../specs/providers/pikpak/catalog.json"),
                &[(LOGIN_OPERATION, AdapterKind::Fake)],
            )
            .unwrap(),
        )
    }

    #[tokio::test(start_paused = true)]
    async fn upload_whole_fence_change_before_backoff_returns_immediately() {
        let capability = capability();
        let auth = Arc::new(TestAuth::runner());
        let session = Arc::new(SessionService::new(
            "runner-test".into(),
            capability.clone(),
            Some(auth.clone()),
            Arc::new(StubCredentialStore::default()),
        ));
        let started = session.start_login().await.unwrap();
        session.run_login(&started.attempt_id).await;
        let sid = session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        let epoch = session
            .with_committed_account(&sid, None, |epoch, _| Ok(epoch))
            .unwrap();
        let fence = UploadFence {
            session: session.clone(),
            capability,
            expected: sid.clone(),
            epoch,
        };
        session
            .logout(LogoutInput {
                expected_session_id: Some(sid),
                ..Default::default()
            })
            .await
            .unwrap();
        let (_stop_tx, stop_rx) = mpsc::channel(1);
        let interrupted = Arc::new(AtomicBool::new(false));
        let sleeper = super::StopSleeper {
            stop: Arc::new(tokio::sync::Mutex::new(stop_rx)),
            interrupted: Arc::clone(&interrupted),
            fence: fence.clone(),
        };
        let start = tokio::time::Instant::now();
        sleeper.sleep(8_000).await;
        assert_eq!(
            start.elapsed(),
            Duration::ZERO,
            "a fence change must skip the backoff sleep"
        );
        assert!(!interrupted.load(Ordering::SeqCst));
        assert_eq!(fence.check().err(), Some(DomainError::SessionChanged));
    }
}

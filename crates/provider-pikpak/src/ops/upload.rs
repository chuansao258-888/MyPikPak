use std::sync::{Arc, Mutex};

use mypikpak_core::transfers::ports::{
    TransferFuture, UploadPart, UploadPlan, UploadRemote, UploadResult, UploadWrite,
};
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    session::AccountScope,
    transfers::{OperationId, UploadReceipt},
};

use crate::ops::client::{Client, request};
use crate::ops::folder_path::{FolderPaths, ensure_relative_dir};
use crate::ops::upload_session::{
    self, PollAnswer, SessionKey, SessionStore, UPLOAD_PARTS_MAX, UploadSession,
};
use crate::transport::{
    ApiTransport, HandleSource, ObjectError, ObjectPart, ObjectStorage, Sleeper, TokioSleeper,
};
use crate::wire::{ProbeWire, TaskPhase, decode_task, resumable};

/// PV-30: the transfer engine only knows `OutcomeUnknown` for ambiguous
/// results; the write-side `MutationUnknown` is converted at this port.
fn ambiguous(error: DomainError) -> DomainError {
    match error {
        DomainError::MutationUnknown => DomainError::OutcomeUnknown,
        other => other,
    }
}

/// PV-25 status helper: an object-storage 403 means the session's
/// temporary credentials are no longer accepted.
fn credentials_expired(error: &ObjectError) -> bool {
    matches!(error, ObjectError::Status(403))
}

pub struct PikPakUpload<T: ApiTransport, O: ObjectStorage + ?Sized, S: Sleeper = TokioSleeper> {
    client: Client<T, S>,
    object: Arc<O>,
    sessions: Arc<Mutex<SessionStore>>,
    paths: Arc<FolderPaths>,
    probe_locks: upload_session::OperationLocks,
    handle_source: HandleSource,
}

impl<T: ApiTransport, O: ObjectStorage + ?Sized> PikPakUpload<T, O, TokioSleeper> {
    pub fn new(transport: T, object: Arc<O>, handle_source: HandleSource) -> Self {
        Self::with_sleeper(transport, object, handle_source, TokioSleeper)
    }
}

impl<T: ApiTransport, O: ObjectStorage + ?Sized, S: Sleeper> PikPakUpload<T, O, S> {
    pub fn with_sleeper(
        transport: T,
        object: Arc<O>,
        handle_source: HandleSource,
        sleeper: S,
    ) -> Self {
        Self {
            client: Client::with_sleeper(transport, sleeper),
            object,
            sessions: Arc::new(Mutex::new(SessionStore::default())),
            paths: Arc::new(FolderPaths::default()),
            probe_locks: upload_session::OperationLocks::default(),
            handle_source,
        }
    }

    pub fn session_count(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }

    pub fn folder_cache_len(&self) -> usize {
        self.paths.len()
    }

    fn session_key(account: &AccountScope, operation: &OperationId) -> SessionKey {
        (account.clone(), operation.0.clone())
    }

    fn next_handle(&self) -> Result<String, DomainError> {
        // PV-24: the checkpoint handle is a fresh random value from the
        // injected source; it contains no uploadId and no credentials.
        (self.handle_source)().ok_or(DomainError::OutcomeUnknown)
    }

    fn store_session(&self, key: SessionKey, session: UploadSession) -> Result<(), DomainError> {
        let plan = session.plan;
        let handle = self.next_handle()?;
        let mut sessions = self.sessions.lock().unwrap();
        sessions.insert(
            key,
            handle,
            plan,
            Arc::new(tokio::sync::Mutex::new(session)),
        );
        Ok(())
    }

    /// PV-24/PV-25: burn the session (best-effort multipart abort);
    /// core restarts the operation from a fresh probe.
    async fn burn_session(&self, key: &SessionKey, state: &mut UploadSession) {
        let aborted = match (state.credentials.take(), state.upload_id.take()) {
            (Some(credentials), Some(upload_id)) => Some((credentials, upload_id)),
            (credentials, _) => {
                state.credentials = credentials;
                None
            }
        };
        self.sessions.lock().unwrap().remove(key);
        if let Some((credentials, upload_id)) = aborted {
            // Cancel/discard is best-effort; failures are ignored.
            let _ = self.object.abort(&credentials, &upload_id).await;
        }
    }
}

impl<T: ApiTransport, O: ObjectStorage + ?Sized, S: Sleeper> UploadRemote
    for PikPakUpload<T, O, S>
{
    /// PV-21 / TRN-10: instant-hit probe. It creates the server-side
    /// entry, so it is a write (PV-09/PV-17) and is sent at most once per
    /// operation: with a live in-memory session the stored plan is
    /// returned without any request.
    fn probe_instant<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadPlan> {
        Box::pin(async move {
            let key = Self::session_key(account, request.operation);
            // PV5-06: two concurrent probes of one operation share one
            // write; the per-operation async lock is held across awaits
            // by design.
            let probe_lock = self.probe_locks.get(&key);
            let probe_guard = probe_lock.lock().await;
            let existing = {
                let sessions = self.sessions.lock().unwrap();
                sessions.get(&key).map(|(_, _, plan)| plan)
            };
            if let Some(plan) = existing {
                return Ok(plan);
            }
            // PV-22: reject an over-limit file before creating anything.
            let plan = upload_session::upload_plan(request.size)?;
            let parent_id = ensure_relative_dir(
                &self.client,
                &self.paths,
                request.target.folder.as_ref(),
                &request.target.folder_group,
                &request.target.relative_dir,
            )
            .await
            .map_err(ambiguous)?;
            // The probe is a write; the accepted-but-malformed answer
            // cannot prove what the server did (ERR-02): ambiguous.
            let response = self
                .client
                .send_write(upload_session::probe_request(&parent_id, request))
                .await
                .map_err(ambiguous)?;
            let probe =
                resumable::parse_probe(&response.body).map_err(|_| DomainError::OutcomeUnknown)?;
            match probe {
                ProbeWire::Instant {
                    entry_id,
                    final_name,
                } => {
                    // PV-21: the instant-hit receipt is cached so
                    // `commit_instant` never sends a request.
                    self.store_session(
                        key,
                        UploadSession::instant(UploadReceipt {
                            remote_entry_id: EntryId(entry_id),
                            final_name,
                        }),
                    )?;
                    drop(probe_guard);
                    Ok(UploadPlan::InstantHit)
                }
                ProbeWire::Resumable {
                    credentials,
                    task_id,
                } => {
                    self.store_session(key, UploadSession::resumable(plan, credentials, task_id))?;
                    drop(probe_guard);
                    Ok(plan)
                }
            }
        })
    }

    /// PV-21: `commit_instant` only returns the cached instant-hit
    /// receipt and never sends a request.
    fn commit_instant<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            let key = Self::session_key(account, request.operation);
            let session = {
                let sessions = self.sessions.lock().unwrap();
                sessions.get(&key).map(|(_, session, _)| session)
            };
            let Some(session) = session else {
                // Without the cached receipt we cannot tell whether the
                // entry was created; never replay the probe silently.
                return Err(DomainError::OutcomeUnknown);
            };
            let state = session.lock().await;
            state
                .instant_receipt
                .clone()
                .ok_or(DomainError::InvalidInput)
        })
    }

    /// TRN-11: single-PUT upload for small files, then the task poll.
    fn upload_whole<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        bytes: Vec<u8>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            if bytes.len() as u64 != request.size {
                return Err(DomainError::InvalidInput);
            }
            let key = Self::session_key(account, request.operation);
            let session = {
                let sessions = self.sessions.lock().unwrap();
                sessions.get(&key).map(|(_, session, _)| session)
            };
            let Some(session) = session else {
                return Err(DomainError::CheckpointRejected);
            };
            let mut state = session.lock().await;
            let Some(credentials) = state.credentials.clone() else {
                return Err(DomainError::InvalidInput);
            };
            let Some(task_id) = state.task_id.clone() else {
                return Err(DomainError::InvalidInput);
            };
            // PV-30: once the PUT is issued its fate is unverifiable.
            state.put_attempted = true;
            match self.object.put(&credentials, bytes).await {
                // A definite 4xx proves nothing landed: clear the flag
                // and hand core a retryable error (PV-25/PV-30).
                Err(ObjectError::Status(400..=499)) => {
                    state.put_attempted = false;
                    return Err(DomainError::NetworkFailed);
                }
                Err(_) => return Err(DomainError::NetworkFailed),
                Ok(()) => {
                    // Bytes landed; the server verifies asynchronously.
                    // From here the operation can no longer be `Absent`.
                    state.complete_sent = true;
                }
            }
            match upload_session::wait_upload_task(&self.client, &task_id).await {
                PollAnswer::Completed(file_id) => {
                    let Some(receipt) =
                        upload_session::read_receipt(&self.client, file_id.as_deref()).await
                    else {
                        return Err(DomainError::OutcomeUnknown);
                    };
                    state.receipt = Some(receipt.clone());
                    state.forget_credentials();
                    Ok(receipt)
                }
                // The object was submitted; a stuck or failed task is an
                // unknown result for reconcile, never a fake failure.
                PollAnswer::Failed | PollAnswer::TimedOut => Err(DomainError::OutcomeUnknown),
            }
        })
    }

    /// PV-24 / TRN-11: ordered multipart upload.
    fn upload_part<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        part: UploadPart<'a>,
    ) -> TransferFuture<'a, (String, u64, Option<UploadReceipt>)> {
        Box::pin(async move {
            let key = Self::session_key(account, request.operation);
            let found = {
                let sessions = self.sessions.lock().unwrap();
                match part.session {
                    Some(handle) => sessions.handle(handle).and_then(|(owner, session)| {
                        // PV-31: a handle owned by another
                        // account+operation is refused; the foreign
                        // session stays untouched.
                        (owner == key).then(|| (handle.to_owned(), session))
                    }),
                    None => sessions
                        .get(&key)
                        .map(|(handle, session, _)| (handle, session)),
                }
            };
            let Some((handle, session)) = found else {
                // PV-24: an unknown handle (restart or burned session)
                // makes the checkpoint unusable; core starts fresh.
                return Err(DomainError::CheckpointRejected);
            };
            let mut state = session.lock().await;
            if matches!(state.plan, UploadPlan::InstantHit) {
                return Err(DomainError::InvalidInput);
            }
            let end = part
                .offset
                .checked_add(part.bytes.len() as u64)
                .ok_or(DomainError::InvalidInput)?;
            // PV-24: replaying the last completed segment returns the
            // recorded result without touching object storage.
            if let Some((done_start, done_end, receipt)) = &state.last_segment
                && *done_start == part.offset
                && *done_end == end
            {
                return Ok((handle, end, receipt.clone()));
            }
            if part.offset != state.next_offset {
                self.burn_session(&key, &mut state).await;
                return Err(DomainError::CheckpointRejected);
            }
            if part.bytes.is_empty() || end > request.size || part.last != (end == request.size) {
                return Err(DomainError::InvalidInput);
            }
            let Some(credentials) = state.credentials.clone() else {
                return Err(DomainError::InvalidInput);
            };
            let Some(task_id) = state.task_id.clone() else {
                return Err(DomainError::InvalidInput);
            };
            if state.upload_id.is_none() {
                match self.object.initiate(&credentials).await {
                    Ok(upload_id) => state.upload_id = Some(upload_id),
                    Err(error) if credentials_expired(&error) => {
                        self.burn_session(&key, &mut state).await;
                        return Err(DomainError::CheckpointRejected);
                    }
                    // PV-25: `initiate` never committed anything, so its
                    // failure is definite and core may retry.
                    Err(_) => return Err(DomainError::NetworkFailed),
                }
            }
            let Some(upload_id) = state.upload_id.clone() else {
                return Err(DomainError::InvalidInput);
            };
            if state.parts.len() as u64 >= UPLOAD_PARTS_MAX {
                return Err(DomainError::UploadLimitExceeded);
            }
            let completed: u32 = state
                .parts
                .len()
                .try_into()
                .map_err(|_| DomainError::UploadLimitExceeded)?;
            let part_number = completed + 1;
            let etag = match self
                .object
                .put_part(&credentials, &upload_id, part_number, part.bytes)
                .await
            {
                Ok(etag) => etag,
                Err(error) if credentials_expired(&error) => {
                    // PV-24: expired temporary credentials burn the
                    // session; core restarts from a fresh probe.
                    self.burn_session(&key, &mut state).await;
                    return Err(DomainError::CheckpointRejected);
                }
                // Other part failures are retryable at the same offset.
                Err(_) => return Err(DomainError::NetworkFailed),
            };
            state.parts.push(ObjectPart { part_number, etag });
            state.next_offset = end;
            state.last_segment = Some((part.offset, end, None));
            if !part.last {
                return Ok((handle, end, None));
            }
            // PV-25/PV-26: from the moment `complete` is sent, every
            // failure is the ambiguous outcome.
            state.complete_sent = true;
            let parts = state.parts.clone();
            self.object
                .complete(&credentials, &upload_id, parts)
                .await
                .map_err(|_| DomainError::OutcomeUnknown)?;
            match upload_session::wait_upload_task(&self.client, &task_id).await {
                PollAnswer::Completed(file_id) => {
                    let Some(receipt) =
                        upload_session::read_receipt(&self.client, file_id.as_deref()).await
                    else {
                        return Err(DomainError::OutcomeUnknown);
                    };
                    state.receipt = Some(receipt.clone());
                    state.last_segment = Some((part.offset, end, Some(receipt.clone())));
                    // PV-31: credentials and uploadId do not
                    // outlive the receipt.
                    state.forget_credentials();
                    Ok((handle, end, Some(receipt)))
                }
                PollAnswer::Failed | PollAnswer::TimedOut => Err(DomainError::OutcomeUnknown),
            }
        })
    }

    /// PV-26: reconcile answer for one upload operation.
    fn get_upload_result<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async move {
            let key = Self::session_key(account, operation);
            let session = {
                let sessions = self.sessions.lock().unwrap();
                sessions.get(&key).map(|(_, session, _)| session)
            };
            let Some(session) = session else {
                // PV-26: without a session (e.g. after a restart)
                // nothing can be proven absent.
                return Ok(UploadResult::Unknown);
            };
            let mut state = session.lock().await;
            if let Some(receipt) = state.receipt.as_ref().or(state.instant_receipt.as_ref()) {
                return Ok(UploadResult::Confirmed(receipt.clone()));
            }
            // PV-30: an issued whole PUT must settle through the task,
            // never as `Absent`.
            if !state.complete_sent && !state.put_attempted {
                return Ok(UploadResult::Absent);
            }
            let Some(task_id) = state.task_id.clone() else {
                return Ok(UploadResult::Unknown);
            };
            // One CLD-03 query settles the completed-but-unconfirmed case.
            let mut get = request("GET", "/drive/v1/tasks", vec![], None);
            get.push_segment(&task_id);
            let Ok(response) = self.client.read(get).await else {
                return Ok(UploadResult::Unknown);
            };
            let Ok(task) = decode_task(&response.body) else {
                return Ok(UploadResult::Unknown);
            };
            match task.phase {
                Some(TaskPhase::Complete) => {
                    match upload_session::read_receipt(&self.client, task.file_id.as_deref()).await
                    {
                        Some(receipt) => {
                            state.receipt = Some(receipt.clone());
                            state.forget_credentials();
                            Ok(UploadResult::Confirmed(receipt))
                        }
                        None => Ok(UploadResult::Unknown),
                    }
                }
                // The task failed after `complete`: the multipart session
                // is burned and the upload can be re-run from scratch.
                Some(TaskPhase::Error) => Ok(UploadResult::Failed { retryable: true }),
                _ => Ok(UploadResult::Unknown),
            }
        })
    }
}

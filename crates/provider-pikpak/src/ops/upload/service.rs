use std::sync::{Arc, Mutex};

use bytes::Bytes;
use mypikpak_core::{
    sync::lock,
    transfers::{
        UploadAnswer, UploadPace,
        ports::{
            MultipartDonePart, MultipartSessionInfo, TransferFuture, UploadMultipartCheckpoint,
            UploadPart, UploadPlan, UploadRemote, UploadRemoteRef, UploadResult, UploadWrite,
        },
    },
};
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    http::HttpClass,
    session::AccountScope,
    transfers::{OperationId, UploadReceipt},
};

use crate::ops::client::{Client, request};
use crate::ops::folder_path::{FolderPaths, ensure_relative_dir};
use crate::ops::upload::diag;
use crate::ops::upload::paced::PacedFile;
use crate::ops::upload::session as upload_session;
use crate::ops::upload::session::{
    PollAnswer, SessionKey, SessionStore, UPLOAD_PARTS_MAX, UploadSession,
};
use crate::transport::{
    ApiTransport, HandleSource, ObjectCredentials, ObjectError, ObjectPart, ObjectStorage, Sleeper,
    TokioSleeper, classify,
};
use crate::wire::{ProbeWire, TaskPhase, decode_task, resumable};

/// PV-30: the transfer engine only knows `OutcomeUnknown` for ambiguous
/// results; the write-side `MutationUnknown` is converted at this port.
pub(super) fn ambiguous(error: DomainError) -> DomainError {
    match error {
        DomainError::MutationUnknown => DomainError::OutcomeUnknown,
        other => other,
    }
}

/// LUP-B18: a folder-job file sends no receipt read. Its receipt is
/// synthesized from the polled file id and the requested name; the end check
/// of the job (LUP-B18) compares the landed listing instead. `None` for every
/// normal upload, which keeps the receipt GET.
fn job_receipt(request: &UploadWrite<'_>, file_id: Option<String>) -> Option<UploadReceipt> {
    if !mypikpak_domain::transfers::is_upload_job_operation(request.operation) {
        return None;
    }
    Some(UploadReceipt {
        remote_entry_id: EntryId(file_id?),
        final_name: request.target.name.clone(),
    })
}

/// PV-25 status helper: an object-storage 403 means the session's
/// temporary credentials are no longer accepted.
pub(super) fn credentials_expired(error: &ObjectError) -> bool {
    classify::object_status_code(error)
        .is_some_and(|status| classify::status_class(status, false) == HttpClass::PermissionDenied)
}

pub struct PikPakUpload<T: ApiTransport, O: ObjectStorage + ?Sized, S: Sleeper = TokioSleeper> {
    pub(super) client: Client<T, S>,
    pub(super) object: Arc<O>,
    pub(super) sessions: Arc<Mutex<SessionStore>>,
    pub(super) paths: Arc<FolderPaths>,
    pub(super) probe_locks: upload_session::OperationLocks,
    /// TRF-U05 (c): operations whose last create ended ambiguous. A later
    /// probe for the same operation confirms a same-name COMPLETE child by
    /// list before it would create again (UPL-PR-6).
    pub(super) ambiguous_creates: Arc<Mutex<std::collections::HashSet<upload_session::SessionKey>>>,
    handle_source: HandleSource,
    /// LUP-B20: the gate of the engine; one of its own until that is bound.
    pace: Mutex<Arc<UploadPace>>,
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
            ambiguous_creates: Arc::new(Mutex::new(std::collections::HashSet::new())),
            handle_source,
            pace: Mutex::new(Arc::new(UploadPace::unbound())),
        }
    }

    /// The requests of one upload go through this (LUP-B20/B22).
    pub(super) fn paced<'a>(&self, operation: &'a OperationId) -> PacedFile<'a> {
        PacedFile::new(Arc::clone(&lock(&self.pace)), operation)
    }

    /// The upload id of a multipart session; the first part asks for it.
    pub(super) async fn object_upload_id(
        &self,
        file: &PacedFile<'_>,
        key: &SessionKey,
        session: &upload_session::Session,
        credentials: &ObjectCredentials,
    ) -> Result<String, DomainError> {
        let initiated = self.object.initiate(credentials).await;
        file.object(&initiated, UploadAnswer::Answered);
        match initiated {
            Ok(upload_id) => {
                let mut state = session.lock().await;
                Ok(state.upload_id.get_or_insert(upload_id).clone())
            }
            Err(error) if credentials_expired(&error) => {
                let mut state = session.lock().await;
                self.burn_session(key, &mut state).await;
                Err(DomainError::CheckpointRejected)
            }
            Err(_) => Err(DomainError::NetworkFailed),
        }
    }

    /// Waits for the task of a submitted object, up to its receipt. A stuck or
    /// failed task is an unknown result for reconcile, never a fake failure.
    pub(super) async fn await_receipt(
        &self,
        file: &PacedFile<'_>,
        request: &UploadWrite<'_>,
        task_id: &str,
    ) -> Result<UploadReceipt, DomainError> {
        match upload_session::wait_upload_task(&self.client, file, task_id).await {
            PollAnswer::Completed(file_id) => self
                .task_receipt(file, request, file_id)
                .await
                .ok_or(DomainError::OutcomeUnknown),
            PollAnswer::Failed | PollAnswer::TimedOut => Err(DomainError::OutcomeUnknown),
        }
    }

    async fn task_receipt(
        &self,
        file: &PacedFile<'_>,
        request: &UploadWrite<'_>,
        file_id: Option<String>,
    ) -> Option<UploadReceipt> {
        match job_receipt(request, file_id.clone()) {
            Some(receipt) => Some(receipt),
            None => upload_session::read_receipt(&self.client, file, file_id.as_deref()).await,
        }
    }

    pub fn session_count(&self) -> usize {
        lock(&self.sessions).len()
    }

    pub fn folder_cache_len(&self) -> usize {
        self.paths.len()
    }

    /// LUPB2-13: the folder ids of an account end with its session.
    pub fn clear_folder_account(&self, account: &str) {
        self.paths.clear_account(account);
    }

    pub(super) fn session_key(account: &AccountScope, operation: &OperationId) -> SessionKey {
        (account.clone(), operation.0.clone())
    }

    fn next_handle(&self) -> Result<String, DomainError> {
        // PV-24: the checkpoint handle is a fresh random value from the
        // injected source; it contains no uploadId and no credentials.
        (self.handle_source)().ok_or(DomainError::OutcomeUnknown)
    }

    pub(super) fn store_session(
        &self,
        key: SessionKey,
        session: UploadSession,
    ) -> Result<(), DomainError> {
        let plan = session.plan;
        let handle = self.next_handle()?;
        let mut sessions = lock(&self.sessions);
        sessions.insert(
            key,
            handle,
            plan,
            Arc::new(tokio::sync::Mutex::new(session)),
        );
        Ok(())
    }

    pub(super) fn lookup_session(
        &self,
        key: &SessionKey,
        handle: Option<&str>,
    ) -> Option<(String, upload_session::Session)> {
        let sessions = lock(&self.sessions);
        match handle {
            Some(handle) => sessions.handle(handle).and_then(|(owner, session)| {
                // PV-31: a handle owned by another account+operation is refused.
                (owner == *key).then(|| (handle.to_owned(), session))
            }),
            None => sessions
                .get(key)
                .map(|(handle, session, _)| (handle, session)),
        }
    }

    /// PV-24/PV-25: burn the session (best-effort multipart abort);
    /// core restarts the operation from a fresh probe.
    pub(super) async fn burn_session(&self, key: &SessionKey, state: &mut UploadSession) {
        let aborted = match (state.credentials.take(), state.upload_id.take()) {
            (Some(credentials), Some(upload_id)) => Some((credentials, upload_id)),
            (credentials, _) => {
                state.credentials = credentials;
                None
            }
        };
        lock(&self.sessions).remove(key);
        // TRF-U05 (c): a burned session may leave an unfinished server-side
        // entry; the next probe confirms it by name before creating again.
        lock(&self.ambiguous_creates).insert(key.clone());
        if let Some((credentials, upload_id)) = aborted {
            // Cancel/discard is best-effort; failures are ignored.
            let _ = self.object.abort(&credentials, &upload_id).await;
        }
    }

    pub(super) fn note_ambiguous_create(&self, key: &SessionKey) {
        lock(&self.ambiguous_creates).insert(key.clone());
    }

    pub(super) fn clear_ambiguous_create(&self, key: &SessionKey) {
        lock(&self.ambiguous_creates).remove(key);
    }

    pub(super) fn has_ambiguous_create(&self, key: &SessionKey) -> bool {
        lock(&self.ambiguous_creates).contains(key)
    }

    pub(super) async fn ensure_upload_parent(
        &self,
        account: &AccountScope,
        request: &UploadWrite<'_>,
    ) -> Result<String, DomainError> {
        ensure_relative_dir(
            &self.client,
            &self.paced(request.operation),
            &self.paths,
            account,
            request.target.folder.as_ref(),
            &request.target.relative_dir,
            mypikpak_domain::transfers::is_upload_job_operation(request.operation),
        )
        .await
        .map_err(ambiguous)
    }

    /// TRF-U02 step 5 / TRF-U05 (c): one list page of the target folder
    /// (same request family as `find_folder`, filtered by name) settles an
    /// ambiguous create: a non-folder COMPLETE child with this name and
    /// size is confirmed instead of sending another create.
    pub(super) async fn confirm_existing_child(
        &self,
        parent_id: &str,
        request: &UploadWrite<'_>,
    ) -> Option<UploadReceipt> {
        self.find_complete_child(parent_id, request, Some(request.hash))
            .await
            .ok()
            .flatten()
    }

    async fn find_complete_child(
        &self,
        parent_id: &str,
        request: &UploadWrite<'_>,
        hash: Option<&str>,
    ) -> Result<Option<UploadReceipt>, DomainError> {
        let page_size = if mypikpak_domain::transfers::is_upload_job_operation(request.operation) {
            mypikpak_domain::limits::API_PAGE_SCAN_ITEMS
        } else {
            mypikpak_domain::limits::API_PAGE_DEFAULT_ITEMS
        };
        let file = self.paced(request.operation);
        let found = crate::ops::folder_path::find_child(
            &self.client,
            Some(&file),
            parent_id,
            &request.target.name,
            crate::transport::tuning::MAX_FOLDER_PAGES,
            page_size,
            &|child, wire| {
                child.kind != mypikpak_domain::drive::EntryKind::Folder
                    && wire.phase.as_deref() == Some("PHASE_TYPE_COMPLETE")
                    && wire.size == Some(request.size)
                    && hash.is_none_or(|hash| {
                        wire.hash
                            .as_deref()
                            .is_some_and(|value| value.eq_ignore_ascii_case(hash))
                    })
            },
        )
        .await?;
        Ok(found.map(|(entry, _)| UploadReceipt {
            remote_entry_id: entry.id,
            final_name: entry.name,
        }))
    }

    /// TRF-U05 (c): send the TRN-10 create; on `MutationUnknown` re-send the
    /// same body up to 3 times with 1/2/4 s backoff. Before EVERY re-send the
    /// target folder is checked by name (UPL-PR-6) and a landed COMPLETE child
    /// settles the probe without another write. There is no `file.id`
    /// back-fill: `send_write` drops the 5xx body, so the re-send is the whole
    /// repair. A still-ambiguous end is remembered so the next probe for this
    /// operation confirms by name before creating. Every send takes a pass of
    /// its own (LUP-B20); a 429 is not repeated here (LUP-B23).
    pub(super) async fn send_create_body(
        &self,
        key: &SessionKey,
        parent_id: &str,
        request: &UploadWrite<'_>,
        remote_file_id: Option<&str>,
    ) -> Result<serde_json::Value, DomainError> {
        let file = self.paced(request.operation);
        let body = upload_session::probe_request(parent_id, request, remote_file_id);
        let mut slept = crate::ops::upload::stats::SleptGuard::default();
        let resends = std::iter::once(0_u64).chain(upload_session::CREATE_RESEND_MS);
        for (index, wait_ms) in resends.enumerate() {
            // LUP-B24: without a pass there is nothing to check for either.
            if index > 0 && !file.is_cut() {
                self.client.sleeper().sleep(wait_ms).await;
                slept.add(wait_ms);
                if !file.is_cut()
                    && let Some(receipt) = self.confirm_existing_child(parent_id, request).await
                {
                    self.clear_ambiguous_create(key);
                    return Ok(serde_json::json!({
                        "file": {
                            "id": receipt.remote_entry_id.0,
                            "name": receipt.final_name,
                            "phase": "PHASE_TYPE_COMPLETE",
                        }
                    }));
                }
            }
            let pass = match file.pass().await {
                Ok(pass) => pass,
                Err(error) => {
                    if index > 0 {
                        self.note_ambiguous_create(key);
                    }
                    return Err(error);
                }
            };
            let stage = diag::UploadStage::new("probe", index as u32 + 1);
            match file.create(&self.client, body.clone(), pass).await {
                Ok(response) => {
                    stage.done(&diag::status_tag(response.status), "ok");
                    self.clear_ambiguous_create(key);
                    return Ok(response.body);
                }
                // LC-77: a repeat that never left says nothing about the send before it.
                Err(failure)
                    if failure.error == DomainError::MutationUnknown
                        || (index > 0 && failure.error == DomainError::NetworkFailed) =>
                {
                    // Keep the mark even if a cut stops the by-name check.
                    self.note_ambiguous_create(key);
                    if index + 1 < 1 + upload_session::CREATE_RESEND_MS.len() {
                        stage.retryable_with(
                            &DomainError::MutationUnknown,
                            failure.status,
                            failure.server_code.as_deref(),
                            failure.retry_after_ms,
                        );
                    } else {
                        stage.failed_with(
                            &DomainError::MutationUnknown,
                            failure.status,
                            failure.server_code.as_deref(),
                            failure.retry_after_ms,
                        );
                    }
                }
                Err(failure) => {
                    stage.failed_with(
                        &failure.error,
                        failure.status,
                        failure.server_code.as_deref(),
                        failure.retry_after_ms,
                    );
                    // LUPB2-14: a parent the server no longer knows is resolved anew.
                    if failure.error == DomainError::DriveNotFound {
                        self.paths.forget_id(&key.0, parent_id);
                    }
                    return Err(ambiguous(failure.error));
                }
            }
        }
        self.note_ambiguous_create(key);
        Err(DomainError::OutcomeUnknown)
    }
}

impl<T: ApiTransport, O: ObjectStorage + ?Sized, S: Sleeper> UploadRemote
    for PikPakUpload<T, O, S>
{
    fn bind_pace(&self, pace: Arc<UploadPace>) {
        *lock(&self.pace) = pace;
    }

    fn upload_target_entry<'a>(
        &'a self,
        operation: &'a OperationId,
        id: &'a EntryId,
    ) -> Option<TransferFuture<'a, mypikpak_domain::drive::DriveEntry>> {
        Some(Box::pin(async move {
            if id.0.trim().is_empty() {
                return Err(DomainError::InvalidInput);
            }
            let file = self.paced(operation);
            let wire = self.client.fetch_file_for(&id.0, Some(&file)).await?;
            crate::wire::decode_entry(&wire).map_err(|_| DomainError::DriveInvalidResponse)
        }))
    }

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
                let sessions = lock(&self.sessions);
                sessions.get(&key).map(|(_, _, plan)| plan)
            };
            if let Some(plan) = existing {
                return Ok(plan);
            }
            // PV-22: reject an over-limit file before creating anything.
            let plan = upload_session::upload_plan(request.size)?;
            let parent_id = self.ensure_upload_parent(account, request).await?;
            // TRF-U02 step 5 / UPL-PR-6: a previous ambiguous create for this
            // operation settles by name before a fresh create goes out.
            if self.has_ambiguous_create(&key)
                && let Some(receipt) = self.confirm_existing_child(&parent_id, request).await
            {
                self.clear_ambiguous_create(&key);
                self.store_session(
                    key,
                    UploadSession::instant(receipt, request.target.name.clone()),
                )?;
                drop(probe_guard);
                return Ok(UploadPlan::InstantHit);
            }
            // The probe is a write; an ambiguous answer is re-sent by the
            // create flow itself (TRF-U05 c). A malformed 2xx cannot prove
            // what the server did (ERR-02): ambiguous.
            let body = self
                .send_create_body(&key, &parent_id, request, None)
                .await?;
            let probe = resumable::parse_probe(&body).map_err(|_| DomainError::OutcomeUnknown)?;
            match probe {
                ProbeWire::Instant {
                    entry_id,
                    final_name,
                } => {
                    // PV-21: the instant-hit receipt is cached so
                    // `commit_instant` never sends a request.
                    self.store_session(
                        key,
                        UploadSession::instant(
                            UploadReceipt {
                                remote_entry_id: EntryId(entry_id),
                                final_name,
                            },
                            request.target.name.clone(),
                        ),
                    )?;
                    drop(probe_guard);
                    Ok(UploadPlan::InstantHit)
                }
                ProbeWire::Resumable {
                    credentials,
                    task_id,
                    remote_file_id,
                } => {
                    self.store_session(
                        key,
                        UploadSession::resumable(
                            plan,
                            credentials,
                            task_id,
                            remote_file_id,
                            request.target.name.clone(),
                        ),
                    )?;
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
                let sessions = lock(&self.sessions);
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
            let file = self.paced(request.operation);
            let session = {
                let sessions = lock(&self.sessions);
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
            // TRF-U05 (a): a re-PUT after an ambiguous attempt first settles
            // by the task (one query, same request as the reconcile read);
            // a Complete task confirms without re-sending bytes.
            if state.put_attempted && state.receipt.is_none() && !state.complete_sent {
                drop(state);
                let answer =
                    upload_session::query_upload_task_once(&self.client, &file, &task_id).await;
                state = session.lock().await;
                if let PollAnswer::Completed(file_id) = answer
                    && let Some(receipt) = self.task_receipt(&file, request, file_id).await
                {
                    state.receipt = Some(receipt.clone());
                    state.forget_credentials();
                    return Ok(receipt);
                }
            }
            // PV-30: once the PUT is issued its fate is unverifiable.
            state.put_attempted = true;
            let stage = diag::UploadStage::new("put", 1);
            let put = self.object.put(&credentials, Bytes::from(bytes)).await;
            file.object(&put, UploadAnswer::Stored);
            match put {
                // TRF-U05 (g): a 403 means the STS died — burn the session so
                // core re-probes with fresh credentials (same as parts).
                Err(error) if credentials_expired(&error) => {
                    stage.object_error(
                        &error,
                        &diag::error_tag(&DomainError::CheckpointRejected),
                        "retry",
                    );
                    state.put_attempted = false;
                    self.burn_session(&key, &mut state).await;
                    return Err(DomainError::CheckpointRejected);
                }
                // LUP-B23: 429 is no fault of the file; it waits with the gate.
                Err(error)
                    if classify::object_status_code(&error)
                        .is_some_and(classify::is_rate_limited) =>
                {
                    stage.object_error(&error, &diag::object_tag(&error), "retry");
                    state.put_attempted = false;
                    return Err(DomainError::RateLimited);
                }
                // UPL-PR-11: any other definite 4xx is a definite failure —
                // never retry it as a transient one.
                Err(error)
                    if classify::object_status_code(&error)
                        .is_some_and(classify::is_client_status) =>
                {
                    stage.object_error(&error, &diag::object_tag(&error), "fail");
                    state.put_attempted = false;
                    return Err(DomainError::FileFailed);
                }
                Err(error) => {
                    stage.object_error(&error, &diag::object_tag(&error), "retry");
                    return Err(DomainError::NetworkFailed);
                }
                Ok(()) => {
                    stage.ok();
                    // Bytes landed; the server verifies asynchronously.
                    // From here the operation can no longer be `Absent`.
                    state.complete_sent = true;
                }
            }
            let receipt = self.await_receipt(&file, request, &task_id).await?;
            state.receipt = Some(receipt.clone());
            state.forget_credentials();
            Ok(receipt)
        })
    }

    /// PV-24 / TRN-11: ordered multipart upload (session lock is never held across OSS I/O).
    fn upload_part<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        part: UploadPart<'a>,
    ) -> TransferFuture<'a, (String, u64, Option<UploadReceipt>)> {
        Box::pin(async move {
            let key = Self::session_key(account, request.operation);
            let file = self.paced(request.operation);
            let Some((handle, session)) = self.lookup_session(&key, part.session) else {
                // PV-24: an unknown handle (restart or burned session)
                // makes the checkpoint unusable; core starts fresh.
                return Err(DomainError::CheckpointRejected);
            };
            let end = part
                .offset
                .checked_add(part.bytes.len() as u64)
                .ok_or(DomainError::InvalidInput)?;
            let (credentials, task_id, existing_upload_id, part_number) = {
                let mut state = session.lock().await;
                if matches!(state.plan, UploadPlan::InstantHit) {
                    return Err(DomainError::InvalidInput);
                }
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
                if part.bytes.is_empty() || end > request.size || part.last != (end == request.size)
                {
                    return Err(DomainError::InvalidInput);
                }
                let Some(credentials) = state.credentials.clone() else {
                    return Err(DomainError::InvalidInput);
                };
                let Some(task_id) = state.task_id.clone() else {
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
                let part_number = part.part_number.unwrap_or(completed + 1);
                (credentials, task_id, state.upload_id.clone(), part_number)
            };
            let upload_id = match existing_upload_id {
                Some(id) => id,
                None => {
                    self.object_upload_id(&file, &key, &session, &credentials)
                        .await?
                }
            };
            let put = self
                .object
                .put_part(&credentials, &upload_id, part_number, part.bytes)
                .await;
            file.object(&put, UploadAnswer::Stored);
            let etag = match put {
                Ok(etag) => etag,
                Err(error)
                    if credentials_expired(&error)
                        || matches!(error, ObjectError::NoSuchUpload) =>
                {
                    let mut state = session.lock().await;
                    self.burn_session(&key, &mut state).await;
                    return Err(DomainError::CheckpointRejected);
                }
                Err(_) => return Err(DomainError::NetworkFailed),
            };
            let parts = {
                let mut state = session.lock().await;
                state
                    .parts
                    .insert(part_number, ObjectPart { part_number, etag });
                state.next_offset = end;
                state.last_segment = Some((part.offset, end, None));
                if !part.last {
                    return Ok((handle, end, None));
                }
                // PV-25/PV-26: from the moment `complete` is sent, every
                // failure is the ambiguous outcome.
                state.complete_sent = true;
                state.parts.values().cloned().collect::<Vec<_>>()
            };
            let completed = self.object.complete(&credentials, &upload_id, parts).await;
            file.object(&completed, UploadAnswer::Answered);
            completed.map_err(|_| DomainError::OutcomeUnknown)?;
            let receipt = self.await_receipt(&file, request, &task_id).await?;
            let mut state = session.lock().await;
            state.receipt = Some(receipt.clone());
            state.last_segment = Some((part.offset, end, Some(receipt.clone())));
            state.forget_credentials();
            Ok((handle, end, Some(receipt)))
        })
    }

    // reuse-ignore: implements the UploadRemote reconciliation port using the PikPak directory resolver
    fn find_landed_upload<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, Option<UploadReceipt>> {
        Box::pin(async move {
            let is_job = mypikpak_domain::transfers::is_upload_job_operation(request.operation);
            let file = self.paced(request.operation);
            let Some(parent) = crate::ops::folder_path::find_upload_target(
                &self.client,
                &file,
                &self.paths,
                account,
                request.target.folder.as_ref(),
                &request.target.relative_dir,
                is_job,
            )
            .await?
            else {
                return Ok(None);
            };
            self.find_complete_child(&parent, request, None).await
        })
    }

    fn supports_parallel_parts(&self) -> bool {
        true
    }

    /// LUP-B14/B18: the read-only target-directory listing of a folder job.
    // reuse-ignore: UploadRemote port impl returning UploadTargetListing; name overlap with the DTO only
    fn list_upload_target<'a>(
        &'a self,
        account: &'a AccountScope,
        target: Option<&'a EntryId>,
        relative_dir: &'a str,
    ) -> TransferFuture<'a, Option<mypikpak_core::transfers::ports::UploadTargetListing>> {
        Box::pin(async move {
            let pace = Arc::clone(&lock(&self.pace));
            let watch = super::paced::PacedList::new(&pace);
            crate::ops::folder_path::list_target_children(
                &self.client,
                &self.paths,
                account,
                target,
                relative_dir,
                Some(&watch),
            )
            .await
            .map_err(ambiguous)
        })
    }

    fn resume_multipart<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        checkpoint: &'a UploadMultipartCheckpoint,
    ) -> TransferFuture<'a, UploadPlan> {
        Box::pin(self.resume_multipart_op(account, request, checkpoint))
    }

    fn init_multipart<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, MultipartSessionInfo> {
        Box::pin(self.init_multipart_op(account, request))
    }

    fn put_multipart_part<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        session_handle: &'a str,
        part_number: u32,
        bytes: Bytes,
    ) -> TransferFuture<'a, MultipartDonePart> {
        Box::pin(self.put_multipart_part_op(account, request, session_handle, part_number, bytes))
    }

    fn complete_multipart<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        session_handle: &'a str,
        parts: &'a [MultipartDonePart],
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(self.complete_multipart_op(account, request, session_handle, parts))
    }

    fn abort_multipart<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        session_handle: &'a str,
    ) -> TransferFuture<'a, ()> {
        Box::pin(self.abort_multipart_op(account, request, session_handle))
    }

    /// PV-26: reconcile answer for one upload operation.
    fn get_upload_result<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async move {
            let key = Self::session_key(account, operation);
            let file = self.paced(operation);
            let session = {
                let sessions = lock(&self.sessions);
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
            // never as `Absent`. TRF-U05 (c): an operation whose create left
            // ambiguous cannot be proven absent either — a hidden pending
            // entry may exist server-side.
            if !state.complete_sent
                && !state.put_attempted
                && !lock(&self.ambiguous_creates).contains(&key)
            {
                return Ok(UploadResult::Absent);
            }
            let Some(task_id) = state.task_id.clone() else {
                return Ok(UploadResult::Unknown);
            };
            // One CLD-03 query settles the completed-but-unconfirmed case.
            let mut get = request("GET", "/drive/v1/tasks", vec![], None);
            get.push_segment(&task_id);
            let Ok(response) = file.read(&self.client, get).await else {
                return Ok(UploadResult::Unknown);
            };
            let Ok(task) = decode_task(&response.body) else {
                return Ok(UploadResult::Unknown);
            };
            match task.phase {
                Some(TaskPhase::Complete) => {
                    // LUP-B18: a folder job sends no receipt read; the receipt
                    // is synthesized from the polled file id and the requested
                    // name like `job_receipt`.
                    if mypikpak_domain::transfers::is_upload_job_operation(operation) {
                        let Some(file_id) = task.file_id.filter(|id| !id.is_empty()) else {
                            return Ok(UploadResult::Unknown);
                        };
                        let receipt = UploadReceipt {
                            remote_entry_id: EntryId(file_id),
                            final_name: state.name.clone(),
                        };
                        state.receipt = Some(receipt.clone());
                        state.forget_credentials();
                        return Ok(UploadResult::Confirmed(receipt));
                    }
                    let receipt =
                        upload_session::read_receipt(&self.client, &file, task.file_id.as_deref())
                            .await;
                    match receipt {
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

    /// TRF-U01: PV-21 — with a live session the probe is answered from the
    /// cache, so it sends no create write and needs no recorded intent.
    fn has_live_session(&self, account: &AccountScope, operation: &OperationId) -> bool {
        let key = Self::session_key(account, operation);
        lock(&self.sessions).get(&key).is_some()
    }

    /// TRF-U01: what the create returned, read straight off the session.
    fn upload_remote_ref<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, Option<UploadRemoteRef>> {
        Box::pin(async move {
            let key = Self::session_key(account, operation);
            Ok(self.session_remote_ref(&key).await)
        })
    }

    /// TRF-U02: settle a pre-restart create by its persisted reference.
    fn get_upload_result_by_ref<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
        remote: &'a UploadRemoteRef,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(self.upload_result_by_ref(account, operation, remote))
    }
}

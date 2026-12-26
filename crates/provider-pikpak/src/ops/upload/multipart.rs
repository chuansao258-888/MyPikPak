use bytes::Bytes;
use mypikpak_core::transfers::{
    UploadAnswer,
    ports::{
        MultipartDonePart, MultipartSessionInfo, UploadMultipartCheckpoint, UploadPlan, UploadWrite,
    },
};
use mypikpak_domain::{
    drive::EntryId, error::DomainError, http::HttpClass, session::AccountScope,
    transfers::UploadReceipt,
};

use crate::ops::upload::diag;
use crate::ops::upload::service::{PikPakUpload, credentials_expired};
use crate::ops::upload::session as upload_session;
use crate::ops::upload::session::UploadSession;
use crate::transport::{ApiTransport, ObjectError, ObjectPart, ObjectStorage, Sleeper, classify};
use crate::wire::{ProbeWire, resumable};

impl<T: ApiTransport, O: ObjectStorage + ?Sized, S: Sleeper> PikPakUpload<T, O, S> {
    pub(super) async fn resume_multipart_op(
        &self,
        account: &AccountScope,
        request: &UploadWrite<'_>,
        checkpoint: &UploadMultipartCheckpoint,
    ) -> Result<UploadPlan, DomainError> {
        let key = Self::session_key(account, request.operation);
        let probe_lock = self.probe_locks.get(&key);
        let _probe_guard = probe_lock.lock().await;
        let parent_id = self.ensure_upload_parent(account, request).await?;
        // TRF-U05 (c): the create half of a resume goes through the same
        // ambiguous re-send + name-confirm flow as the probe.
        let body = self
            .send_create_body(&key, &parent_id, request, Some(&checkpoint.remote_file_id))
            .await?;
        let probe = resumable::parse_probe(&body).map_err(|_| DomainError::OutcomeUnknown)?;
        match probe {
            ProbeWire::Instant {
                entry_id,
                final_name,
            } => {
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
                Ok(UploadPlan::InstantHit)
            }
            ProbeWire::Resumable {
                credentials,
                task_id,
                remote_file_id,
            } => {
                let plan = UploadPlan::Parts {
                    part_bytes: checkpoint.part_bytes,
                };
                let mut session = UploadSession::resumable(
                    plan,
                    credentials,
                    task_id,
                    remote_file_id.or_else(|| Some(checkpoint.remote_file_id.clone())),
                    request.target.name.clone(),
                );
                session.upload_id = Some(checkpoint.upload_id.clone());
                for done in &checkpoint.done_parts {
                    session.parts.insert(
                        done.part_number,
                        ObjectPart {
                            part_number: done.part_number,
                            etag: done.etag.clone(),
                        },
                    );
                }
                self.store_session(key, session)?;
                Ok(plan)
            }
        }
    }

    pub(super) async fn init_multipart_op(
        &self,
        account: &AccountScope,
        request: &UploadWrite<'_>,
    ) -> Result<MultipartSessionInfo, DomainError> {
        let key = Self::session_key(account, request.operation);
        let Some((handle, session)) = self.lookup_session(&key, None) else {
            return Err(DomainError::CheckpointRejected);
        };
        let (credentials, existing_upload_id, remote_file_id) = {
            let state = session.lock().await;
            let Some(credentials) = state.credentials.clone() else {
                return Err(DomainError::InvalidInput);
            };
            (
                credentials,
                state.upload_id.clone(),
                state.remote_file_id.clone().unwrap_or_default(),
            )
        };
        let upload_id = match existing_upload_id {
            Some(id) => id,
            None => {
                let file = self.paced(request.operation);
                self.object_upload_id(&file, &key, &session, &credentials)
                    .await?
            }
        };
        Ok(MultipartSessionInfo {
            session: handle,
            upload_id,
            remote_file_id,
        })
    }

    pub(super) async fn put_multipart_part_op(
        &self,
        account: &AccountScope,
        request: &UploadWrite<'_>,
        session_handle: &str,
        part_number: u32,
        bytes: Bytes,
    ) -> Result<MultipartDonePart, DomainError> {
        let key = Self::session_key(account, request.operation);
        let Some((_, session)) = self.lookup_session(&key, Some(session_handle)) else {
            return Err(DomainError::CheckpointRejected);
        };
        let (credentials, upload_id) = {
            let state = session.lock().await;
            if matches!(state.plan, UploadPlan::InstantHit) {
                return Err(DomainError::InvalidInput);
            }
            if let Some(existing) = state.parts.get(&part_number) {
                return Ok(MultipartDonePart {
                    part_number,
                    etag: existing.etag.clone(),
                });
            }
            let Some(credentials) = state.credentials.clone() else {
                return Err(DomainError::InvalidInput);
            };
            let Some(upload_id) = state.upload_id.clone() else {
                return Err(DomainError::CheckpointRejected);
            };
            (credentials, upload_id)
        };
        // TRF-U07: one redacted `[upload]` line per part send.
        let stage = diag::UploadStage::new("part", 1);
        let put = self
            .object
            .put_part(&credentials, &upload_id, part_number, bytes)
            .await;
        self.paced(request.operation)
            .object(&put, UploadAnswer::Stored);
        let etag = match put {
            Ok(etag) => {
                stage.ok();
                etag
            }
            Err(error)
                if credentials_expired(&error) || matches!(error, ObjectError::NoSuchUpload) =>
            {
                stage.object_error(&error, &diag::object_tag(&error), "retry");
                let mut state = session.lock().await;
                self.burn_session(&key, &mut state).await;
                return Err(DomainError::CheckpointRejected);
            }
            Err(error) => {
                stage.object_error(&error, &diag::object_tag(&error), "retry");
                return Err(DomainError::NetworkFailed);
            }
        };
        let mut state = session.lock().await;
        state.parts.insert(
            part_number,
            ObjectPart {
                part_number,
                etag: etag.clone(),
            },
        );
        Ok(MultipartDonePart { part_number, etag })
    }

    pub(super) async fn complete_multipart_op(
        &self,
        account: &AccountScope,
        request: &UploadWrite<'_>,
        session_handle: &str,
        parts: &[MultipartDonePart],
    ) -> Result<UploadReceipt, DomainError> {
        let key = Self::session_key(account, request.operation);
        let Some((_, session)) = self.lookup_session(&key, Some(session_handle)) else {
            return Err(DomainError::CheckpointRejected);
        };
        let (credentials, upload_id, task_id, ordered_parts) = {
            let mut state = session.lock().await;
            if let Some(receipt) = state.receipt.clone() {
                return Ok(receipt);
            }
            for done in parts {
                state
                    .parts
                    .entry(done.part_number)
                    .or_insert_with(|| ObjectPart {
                        part_number: done.part_number,
                        etag: done.etag.clone(),
                    });
            }
            let Some(credentials) = state.credentials.clone() else {
                return Err(DomainError::InvalidInput);
            };
            let Some(upload_id) = state.upload_id.clone() else {
                return Err(DomainError::CheckpointRejected);
            };
            let Some(task_id) = state.task_id.clone() else {
                return Err(DomainError::InvalidInput);
            };
            state.complete_sent = true;
            let ordered = state.parts.values().cloned().collect::<Vec<_>>();
            (credentials, upload_id, task_id, ordered)
        };
        // TRF-U05 (d): a transport-lost `complete` is re-sent up to 2 more
        // times (the parts landed; only the merge answer was lost). A
        // `NoSuchUpload` after the send proves the merge already finished —
        // settle by the task instead of burning the session.
        let file = self.paced(request.operation);
        let mut slept = crate::ops::upload::stats::SleptGuard::default();
        let resends = std::iter::once(0_u64).chain(upload_session::COMPLETE_RESEND_MS);
        let mut transport_error = None;
        for (index, wait_ms) in resends.enumerate() {
            if index > 0 {
                self.client.sleeper().sleep(wait_ms).await;
                slept.add(wait_ms);
            }
            let stage = diag::UploadStage::new("complete", index as u32 + 1);
            let completed = self
                .object
                .complete(&credentials, &upload_id, ordered_parts.clone())
                .await;
            file.object(&completed, UploadAnswer::Answered);
            match completed {
                Ok(()) => {
                    stage.ok();
                    transport_error = None;
                    break;
                }
                Err(ObjectError::InvalidPartOrder) => {
                    stage.done("invalid_part_order", "retry");
                    let mut state = session.lock().await;
                    state.complete_sent = false;
                    self.burn_session(&key, &mut state).await;
                    return Err(DomainError::CheckpointRejected);
                }
                Err(ObjectError::NoSuchUpload) => {
                    stage.done("no_such_upload", "retry");
                    transport_error = Some(ObjectError::NoSuchUpload);
                    break;
                }
                // LUP-B23/B24: the gate has closed, so nothing is repeated. The
                // file starts again with the parts it has.
                Err(error) if file.is_cut() => {
                    stage.object_error(&error, &diag::object_tag(&error), "retry");
                    return Err(DomainError::OutcomeUnknown);
                }
                Err(error) => {
                    stage.object_error(&error, &diag::object_tag(&error), "retry");
                    // Only the fate-unknown answers are re-sent; a definite
                    // OSS rejection says the merge was refused, not lost.
                    if !matches!(error, ObjectError::NoResponse)
                        && !classify::object_status_code(&error).is_some_and(|status| {
                            classify::status_class(status, true) == HttpClass::AmbiguousWrite
                        })
                    {
                        return Err(DomainError::OutcomeUnknown);
                    }
                    transport_error = Some(error);
                }
            }
        }
        // `NoSuchUpload`: the upload is gone, either already merged or aborted.
        // One bounded task answer settles it; never a fake failure here.
        if !matches!(transport_error, None | Some(ObjectError::NoSuchUpload)) {
            return Err(DomainError::OutcomeUnknown);
        }
        let receipt = self.await_receipt(&file, request, &task_id).await?;
        let mut state = session.lock().await;
        state.receipt = Some(receipt.clone());
        state.forget_credentials();
        Ok(receipt)
    }

    pub(super) async fn abort_multipart_op(
        &self,
        account: &AccountScope,
        request: &UploadWrite<'_>,
        session_handle: &str,
    ) -> Result<(), DomainError> {
        let key = Self::session_key(account, request.operation);
        if let Some((_, session)) = self.lookup_session(&key, Some(session_handle)) {
            let mut state = session.lock().await;
            self.burn_session(&key, &mut state).await;
        }
        Ok(())
    }
}

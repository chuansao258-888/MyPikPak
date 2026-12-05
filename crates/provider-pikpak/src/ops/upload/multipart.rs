use bytes::Bytes;
use mypikpak_core::transfers::ports::{
    MultipartDonePart, MultipartSessionInfo, UploadMultipartCheckpoint, UploadPlan, UploadWrite,
};
use mypikpak_domain::{
    drive::EntryId, error::DomainError, session::AccountScope, transfers::UploadReceipt,
};

use crate::ops::folder_path::ensure_relative_dir;
use crate::ops::upload::service::{PikPakUpload, ambiguous, credentials_expired};
use crate::ops::upload::session as upload_session;
use crate::ops::upload::session::{PollAnswer, UploadSession};
use crate::transport::{ApiTransport, ObjectError, ObjectPart, ObjectStorage, Sleeper};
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
        let parent_id = ensure_relative_dir(
            &self.client,
            &self.paths,
            request.target.folder.as_ref(),
            &request.target.folder_group,
            &request.target.relative_dir,
        )
        .await
        .map_err(ambiguous)?;
        let response = self
            .client
            .send_write(upload_session::probe_request(
                &parent_id,
                request,
                Some(&checkpoint.remote_file_id),
            ))
            .await
            .map_err(ambiguous)?;
        let probe =
            resumable::parse_probe(&response.body).map_err(|_| DomainError::OutcomeUnknown)?;
        match probe {
            ProbeWire::Instant {
                entry_id,
                final_name,
            } => {
                self.store_session(
                    key,
                    UploadSession::instant(UploadReceipt {
                        remote_entry_id: EntryId(entry_id),
                        final_name,
                    }),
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
            None => match self.object.initiate(&credentials).await {
                Ok(upload_id) => {
                    let mut state = session.lock().await;
                    state.upload_id.get_or_insert(upload_id).clone()
                }
                Err(error) if credentials_expired(&error) => {
                    let mut state = session.lock().await;
                    self.burn_session(&key, &mut state).await;
                    return Err(DomainError::CheckpointRejected);
                }
                Err(_) => return Err(DomainError::NetworkFailed),
            },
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
        let etag = match self
            .object
            .put_part(&credentials, &upload_id, part_number, bytes)
            .await
        {
            Ok(etag) => etag,
            Err(error)
                if credentials_expired(&error) || matches!(error, ObjectError::NoSuchUpload) =>
            {
                let mut state = session.lock().await;
                self.burn_session(&key, &mut state).await;
                return Err(DomainError::CheckpointRejected);
            }
            Err(_) => return Err(DomainError::NetworkFailed),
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
        if let Err(error) = self
            .object
            .complete(&credentials, &upload_id, ordered_parts)
            .await
        {
            if matches!(
                error,
                ObjectError::InvalidPartOrder | ObjectError::NoSuchUpload
            ) {
                let mut state = session.lock().await;
                state.complete_sent = false;
                self.burn_session(&key, &mut state).await;
                return Err(DomainError::CheckpointRejected);
            }
            return Err(DomainError::OutcomeUnknown);
        }
        match upload_session::wait_upload_task(&self.client, &task_id).await {
            PollAnswer::Completed(file_id) => {
                let Some(receipt) =
                    upload_session::read_receipt(&self.client, file_id.as_deref()).await
                else {
                    return Err(DomainError::OutcomeUnknown);
                };
                let mut state = session.lock().await;
                state.receipt = Some(receipt.clone());
                state.forget_credentials();
                Ok(receipt)
            }
            PollAnswer::Failed | PollAnswer::TimedOut => Err(DomainError::OutcomeUnknown),
        }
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

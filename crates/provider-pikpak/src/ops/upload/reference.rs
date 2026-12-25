use mypikpak_core::{
    sync::lock,
    transfers::ports::{UploadRemoteRef, UploadResult},
};
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    session::AccountScope,
    transfers::{OperationId, UploadReceipt},
};

use crate::ops::upload::PikPakUpload;
use crate::transport::{ApiTransport, ObjectStorage, Sleeper};
use crate::wire::decode_entry;

/// TRN-10: the only file phase that proves the entry is usable.
const PHASE_COMPLETE: &str = "PHASE_TYPE_COMPLETE";

impl<T: ApiTransport, O: ObjectStorage + ?Sized, S: Sleeper> PikPakUpload<T, O, S> {
    /// TRF-U01: the references the in-memory session holds for an operation.
    pub(super) async fn session_remote_ref(
        &self,
        key: &crate::ops::upload::session::SessionKey,
    ) -> Option<UploadRemoteRef> {
        let session = {
            let sessions = lock(&self.sessions);
            sessions.get(key).map(|(_, session, _)| session)
        }?;
        let state = session.lock().await;
        let file_id = state
            .remote_file_id
            .clone()
            .filter(|id| !id.is_empty())
            .or_else(|| {
                state
                    .instant_receipt
                    .as_ref()
                    .map(|receipt| receipt.remote_entry_id.0.clone())
            });
        Some(UploadRemoteRef {
            remote_file_id: file_id,
            task_id: state.task_id.clone(),
            receipt: state
                .receipt
                .clone()
                .or_else(|| state.instant_receipt.clone()),
        })
    }

    /// TRF-U02 step 4: settle a create that was issued before a restart by
    /// reading the entry it named. Same `GET /drive/v1/files/{id}` request as
    /// `upload_session::read_receipt`; no new endpoint.
    pub(super) async fn upload_result_by_ref(
        &self,
        _account: &AccountScope,
        operation: &OperationId,
        remote: &UploadRemoteRef,
    ) -> Result<UploadResult, DomainError> {
        if let Some(receipt) = &remote.receipt {
            return Ok(UploadResult::Confirmed(receipt.clone()));
        }
        let Some(file_id) = remote.remote_file_id.as_deref().filter(|id| !id.is_empty()) else {
            return Ok(UploadResult::Unknown);
        };
        let file = self.paced(operation);
        let wire = match self.client.fetch_file_for(file_id, Some(&file)).await {
            Ok(wire) => wire,
            // Only a 404 proves the entry is gone (or never landed).
            Err(DomainError::DriveNotFound) => return Ok(UploadResult::Absent),
            // LUP-B24: no answer is a matter of the gate, not of this file.
            Err(
                error @ (DomainError::NetworkFailed
                | DomainError::RateLimited
                | DomainError::RateLimitedFor(_)),
            ) => {
                return Err(error);
            }
            Err(_) => return Ok(UploadResult::Unknown),
        };
        let Ok(entry) = decode_entry(&wire) else {
            return Ok(UploadResult::Unknown);
        };
        if wire.trashed.unwrap_or(false) {
            return Ok(UploadResult::Absent);
        }
        if entry.name.is_empty() {
            // A nameless row cannot be a receipt: it proves nothing (PV-02).
            return Ok(UploadResult::Unknown);
        }
        if wire.phase.as_deref() != Some(PHASE_COMPLETE) {
            return Ok(UploadResult::Unknown);
        }
        Ok(UploadResult::Confirmed(UploadReceipt {
            remote_entry_id: EntryId(file_id.to_owned()),
            final_name: entry.name,
        }))
    }
}

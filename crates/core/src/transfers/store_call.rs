use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    transfers::{
        CommitIntent, FinalFile, StagingFile, TransferId, TransferRequestRecord, TransferState,
        TransferTask,
    },
};

use crate::transfers::{
    ports::{InsertOutcome, StorageError, TransferStore},
    state::storage_error,
};

pub(in crate::transfers) async fn store_call<T>(
    store: &Arc<dyn TransferStore>,
    job: impl FnOnce(&dyn TransferStore) -> Result<T, StorageError> + Send + 'static,
) -> Result<T, DomainError>
where
    T: Send + 'static,
{
    let store = Arc::clone(store);
    crate::shared::store_call::store_call(move || job(store.as_ref()).map_err(storage_error)).await
}

impl crate::transfers::engine::core::Engine {
    // reuse-ignore: binds folder writes to the actor session epoch through SessionService
    pub(in crate::transfers) async fn write_folder_store<T: Send + 'static>(
        &self,
        write: impl FnOnce(&dyn TransferStore) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, DomainError> {
        let current = self.current.as_ref().ok_or(DomainError::SessionChanged)?;
        let store = Arc::clone(&self.store);
        self.session
            .with_committed_write(&current.session_id, Some(current.epoch), move |_| {
                write(store.as_ref()).map_err(storage_error)
            })
            .await
    }
}

/// Placeholder used only when storage failed to open; every method fails so
/// transfer commands report `storage_failed` while login/browse stay usable.
pub(in crate::transfers) struct NullStore;

impl TransferStore for NullStore {
    fn find_request(
        &self,
        _account: &str,
        _request_id: &str,
    ) -> Result<Option<TransferRequestRecord>, StorageError> {
        Err(StorageError::Failed)
    }
    fn insert_request_and_tasks(
        &self,
        _request: &TransferRequestRecord,
        _tasks: &[TransferTask],
    ) -> Result<InsertOutcome, StorageError> {
        Err(StorageError::Failed)
    }
    fn load_account(&self, _account: &str) -> Result<Vec<TransferTask>, StorageError> {
        Err(StorageError::Failed)
    }
    fn save_task_state(
        &self,
        _id: &TransferId,
        _state: TransferState,
        _error_code: Option<&str>,
        _transferred_bytes: Option<u64>,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn save_task_states(
        &self,
        _rows: &[(TransferId, TransferState, Option<&str>, Option<u64>)],
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn checkpoint_progress(
        &self,
        _id: &TransferId,
        _transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn record_staging(&self, _id: &TransferId, _staging: &StagingFile) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn record_commit_intent(
        &self,
        _id: &TransferId,
        _intent: &CommitIntent,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn mark_completed(
        &self,
        _id: &TransferId,
        _final_file: &FinalFile,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn clear_staging(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn clear_commit(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn reset_progress(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn set_source_metadata(
        &self,
        _id: &TransferId,
        _identity: &str,
        _bytes: u64,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn mark_removed(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn set_removal_intent(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn clear_intent(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
}

use mypikpak_domain::transfers::{StagingState, TransferState, TransferTask, UploadTaskRecord};
use tokio::sync::mpsc;

use crate::transfers::{
    state::sanitize_segment,
    upload::UploadCheckpoint,
    views::{TransferEvent, TransferTaskView, UploadTaskView},
};

pub(in crate::transfers) struct Runtime {
    pub(in crate::transfers) task: TransferTask,
    pub(in crate::transfers) upload: Option<UploadTaskRecord>,
    pub(in crate::transfers) unsettled_upload: Option<UploadTaskRecord>,
    pub(in crate::transfers) upload_checkpoint: Option<UploadCheckpoint>,
    /// TRF-U03: hashing bytes, view-only; never upload progress.
    pub(in crate::transfers) hash_bytes: Option<u64>,
    /// This run found the file on the server and sent nothing.
    pub(in crate::transfers) already_on_server: bool,
    pub(in crate::transfers) attempt: u64,
    pub(in crate::transfers) disk_name: String,
    pub(in crate::transfers) candidate_attempt: u32,
    pub(in crate::transfers) committing: bool,
    pub(in crate::transfers) cancel_pending: bool,
    pub(in crate::transfers) restarted_from_scratch: bool,
    pub(in crate::transfers) stop: Option<mpsc::Sender<()>>,
    pub(in crate::transfers) last_tick_ms: u64,
    pub(in crate::transfers) last_checkpoint_ms: u64,
    pub(in crate::transfers) last_checkpoint_bytes: u64,
    pub(in crate::transfers) speed: Option<u64>,
    pub(in crate::transfers) speed_window: (u64, u64),
    /// TRF-U05 (f): in-memory automatic upload re-queues since the last user
    /// action; a manual Retry/Resume resets it.
    pub(in crate::transfers) auto_retries: u32,
    /// TRF-U05 (f): the run whose ambiguous result already consumed the one
    /// automatic reconcile.
    pub(in crate::transfers) auto_reconciled_attempt: u64,
}

impl Runtime {
    pub(in crate::transfers) fn has_commit_permit(&self) -> bool {
        self.committing && self.task.staging_state == StagingState::Committing
    }

    pub(in crate::transfers) fn new(task: TransferTask, now_ms: u64) -> Self {
        let disk_name =
            sanitize_segment(&task.display_name).unwrap_or_else(|| task.transfer_id.0.clone());
        Self {
            task,
            upload: None,
            unsettled_upload: None,
            upload_checkpoint: None,
            hash_bytes: None,
            already_on_server: false,
            attempt: 0,
            disk_name,
            candidate_attempt: 0,
            committing: false,
            cancel_pending: false,
            restarted_from_scratch: false,
            stop: None,
            last_tick_ms: now_ms,
            last_checkpoint_ms: now_ms,
            last_checkpoint_bytes: 0,
            speed: None,
            speed_window: (now_ms, 0),
            auto_retries: 0,
            auto_reconciled_attempt: 0,
        }
    }

    /// TRF-U03: while the source is being hashed the row shows hashing bytes;
    /// the upload bytes themselves stay the confirmed ones.
    pub(in crate::transfers) fn view_bytes(&self) -> u64 {
        self.hash_bytes
            .map_or(self.task.transferred_bytes, |hashed| {
                hashed.max(self.task.transferred_bytes)
            })
    }

    pub(in crate::transfers) fn view(&self) -> TransferTaskView {
        TransferTaskView {
            transfer_id: self.task.transfer_id.clone(),
            upload: self.upload.as_ref().map(|record| {
                Box::new(UploadTaskView {
                    operation_id: record.operation.clone(),
                    target_folder_id: record.target.clone(),
                    source_reverify_required: record.needs_reprobe,
                    hashing: self.hash_bytes.is_some(),
                })
            }),
            source_entry_id: self.task.source_entry_id.clone(),
            // LC-69: the record and the requests keep the staging name.
            name: mypikpak_domain::drive::final_name_of(&self.task.display_name).to_owned(),
            category: self.task.category,
            transferred_bytes: self.view_bytes(),
            total_bytes: self.task.total_bytes,
            speed_bytes_per_sec: if self.task.state == TransferState::Running
                && self.hash_bytes.is_none()
            {
                self.speed
            } else {
                None
            },
            state: self.task.state,
            destination_label: self.task.destination_label.clone(),
            completed_at_ms: self.task.completed_at_ms,
            can_delete_local_file: self.task.state == TransferState::Completed
                && self
                    .task
                    .final_file
                    .as_ref()
                    .is_some_and(|file| file.identity.is_some()),
            error_code: self.task.error_code.clone(),
        }
    }
}

pub(in crate::transfers) struct Subscriber {
    pub(in crate::transfers) sender: mpsc::Sender<TransferEvent>,
    pub(in crate::transfers) resync_pending: bool,
}

#[derive(Clone)]
pub(in crate::transfers) struct CurrentSession {
    pub(in crate::transfers) session_id: String,
    pub(in crate::transfers) epoch: u64,
}

#[cfg(test)]
mod tests {
    use mypikpak_domain::transfers::{
        OperationId, PrivatePath, SourceFingerprint, SourceGrantId, TransferId,
    };

    use super::*;

    #[test]
    fn lc69_the_row_shows_the_final_name_and_the_record_keeps_the_staging_name() {
        let staging = ".movie.nfo.mpk-0123456789ab.tmp";
        let record = UploadTaskRecord {
            transfer_id: TransferId("t-1".into()),
            account: "a".to_owned(),
            request_id: "r".into(),
            item_key: "i".into(),
            grant_id: SourceGrantId("g".into()),
            source: PrivatePath("p".into()),
            fingerprint: SourceFingerprint {
                size_bytes: 1,
                modified_at_unix_ms: 0,
                identity: None,
                content_hash: None,
            },
            target: None,
            target_label: "cloud".into(),
            relative_dir: String::new(),
            name: staging.into(),
            operation: OperationId("o".into()),
            state: TransferState::Queued,
            bytes: 0,
            attempt: 0,
            error: None,
            created_at: 0,
            completed_at: None,
            receipt: None,
            needs_reprobe: false,
            create_issued: false,
            remote_file_id: None,
            remote_task_id: None,
        };
        let runtime = Runtime::from_upload(record, 0);
        assert_eq!(runtime.view().name, "movie.nfo");
        assert_eq!(runtime.task.display_name, staging);
        assert_eq!(runtime.upload.expect("upload").name, staging);
    }
}

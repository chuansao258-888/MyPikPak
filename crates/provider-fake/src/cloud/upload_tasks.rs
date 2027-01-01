//! LC-35: the server task of an upload. The fake keeps no second record of it:
//! the file in the shared drive tree is the upload, running while the file is
//! a pending placeholder, until its task record is deleted.

use mypikpak_core::sync;
use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskKind, CloudTaskRecord, CloudTaskState},
    drive::EntryKind,
};

use super::state::FakeCloud;

const UPLOAD_TASK_PREFIX: &str = "task-";

/// The task id the upload remote reports for the file it creates.
pub(crate) fn upload_task_id(file_id: &str) -> String {
    format!("{UPLOAD_TASK_PREFIX}{file_id}")
}

impl FakeCloud {
    // reuse-ignore: LC-35 builds the existing CloudTaskRecord from the drive tree
    pub(super) fn upload_task(&self, account: &str, task: &CloudTaskId) -> Option<CloudTaskRecord> {
        let key = (account.to_owned(), task.0.clone());
        if sync::lock(&self.state).removed_uploads.contains(&key) {
            return None;
        }
        let tree = sync::lock(&self.tree);
        let node = tree
            .get(account)?
            .get(task.0.strip_prefix(UPLOAD_TASK_PREFIX)?)
            .filter(|node| node.entry.kind == EntryKind::File)?;
        let (state, progress_permille) = if node.pending {
            (CloudTaskState::Running, 0)
        } else {
            (CloudTaskState::Completed, 1000)
        };
        Some(CloudTaskRecord {
            task_id: task.clone(),
            kind: CloudTaskKind::Url,
            state,
            file_name: node.entry.name.clone(),
            file_id: None,
            size_bytes: node.entry.size_bytes,
            progress_permille,
            created_at_unix_ms: None,
            error_code: None,
        })
    }

    /// Deletes the task record only; the file stays. False without a task.
    pub(super) fn remove_upload_task(&self, account: &str, task: &CloudTaskId) -> bool {
        self.upload_task(account, task).is_some()
            && sync::lock(&self.state)
                .removed_uploads
                .insert((account.to_owned(), task.0.clone()))
    }
}

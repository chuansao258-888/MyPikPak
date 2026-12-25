//! 放弃 (LIB-B09): what becomes of the new files of a write that is given up.
//! No step may leave a folder with neither the old nor the new version.

use super::steps::{is_new, named, owned_names, temp};
use crate::library::{LibraryService, ports::CloudWritePort};
use mypikpak_domain::{
    error::DomainError,
    library::{WriteFile, WriteOp, WriteOpStep},
};
use std::sync::Arc;

/// Whether the old version of this file may already be in the trash. An
/// operation of an older beta has no record of that, so from the first step
/// that moves old files on it counts for every file.
fn old_version_moved(op: &WriteOp, file: &WriteFile) -> bool {
    file.replaces.is_some()
        || !op.payload.records_replaced
            && matches!(op.step, WriteOpStep::Replace | WriteOpStep::Rename)
}

impl LibraryService {
    // reuse-ignore: ends one write operation; write_ops_list only reads them
    pub async fn write_discard(
        &self,
        expected: &str,
        id: &str,
        cloud: &dyn CloudWritePort,
    ) -> Result<(), DomainError> {
        let _lock = self.writes.lock().await;
        let (epoch, account) = self.account_epoch(expected)?;
        let Some(op) = self.store.get_write_op(&account, id)? else {
            return Ok(());
        };
        if op.step == WriteOpStep::Done {
            return Ok(());
        }
        let mut others = self.store.list_incomplete(&account)?;
        others.retain(|other| other.op_id != op.op_id);
        // A failed rename can leave a mix of final files and temporary
        // uploads. Never recycle a final name, a pre-existing avatar or an
        // upload that another operation has taken over.
        // A new file whose old version is gone is the only one left: it gets
        // its final name instead of going to the trash.
        for file in op.payload.files.iter().filter(|file| is_new(file)) {
            let temp = temp(file)?;
            let old_moved = old_version_moved(&op, file);
            self.refence(expected, epoch, &account)?;
            let entries = cloud.list(expected, &file.folder_id).await?;
            let Some(entry) = entries.iter().find(|entry| {
                !entry.folder
                    && entry.name == temp
                    && file.entry_id.as_ref().is_none_or(|id| id == &entry.id)
                    && (old_moved || entry.sha1.eq_ignore_ascii_case(&file.sha1))
            }) else {
                continue;
            };
            self.refence(expected, epoch, &account)?;
            if old_moved && named(&entries, &file.name).is_none() {
                cloud.rename(expected, &entry.id, &file.name).await?;
            } else if !owned_names(&others, &file.folder_id).contains(&temp) {
                cloud.trash(expected, &entry.id).await?;
            }
        }
        let store = Arc::clone(&self.store);
        let id = id.to_owned();
        self.session
            .with_committed_write(expected, Some(epoch), move |a| {
                store.delete_write_op(a, &id)
            })
            .await
    }
}

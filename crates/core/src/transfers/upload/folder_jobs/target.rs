use mypikpak_domain::{
    drive::{EntryId, EntryKind, FolderCreateOutcome},
    error::DomainError,
};

use crate::transfers::{
    engine::core::{Engine, EngineCommand},
    upload::UploadAssembly,
};

impl Engine {
    // reuse-ignore: launches destination recreation; count tasks only read local source metadata
    pub(super) fn spawn_job_recreation(&mut self, job_id: &str) {
        let Some((assembly, current)) = self.upload.clone().zip(self.current.clone()) else {
            return;
        };
        let Some(job) = self.folder_jobs.get_mut(job_id) else {
            return;
        };
        if job.recreating_target {
            return;
        }
        job.recreating_target = true;
        let (parent, name) = (
            job.record.target_parent.clone(),
            job.record.target_label.clone(),
        );
        let job_id = job_id.to_owned();
        let tx = self.commands.clone();
        self.spawns.spawn(
            "transfer.upload-folder-recreate",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let result = recreate(&assembly, &current.session_id, &job_id, parent, name).await;
                let _ = tx.send(EngineCommand::UploadFolderTargetReady {
                    job_id,
                    epoch: current.epoch,
                    result,
                });
            },
        );
    }

    // reuse-ignore: applies a folder creation result; maybe_check selects work for a directory comparison
    pub(in crate::transfers) async fn finish_job_recreation(
        &mut self,
        job_id: String,
        epoch: u64,
        result: Result<EntryId, DomainError>,
    ) {
        if self.session_stale() || self.current.as_ref().map(|current| current.epoch) != Some(epoch)
        {
            return;
        }
        let Some(job) = self.folder_jobs.get_mut(&job_id) else {
            return;
        };
        if !std::mem::take(&mut job.recreating_target)
            || job.record.reason.as_deref() != Some("target_deleted")
        {
            return;
        }
        let entry = match result {
            Ok(entry) => entry,
            Err(DomainError::DriveNotFound) => {
                self.stop_job(&job_id, "target_parent_deleted").await;
                return;
            }
            Err(_) => {
                self.maybe_notify_drop(&job_id);
                return;
            }
        };
        let account = job.record.account.clone();
        let written = self
            .write_folder_store({
                let job_id = job_id.clone();
                let entry = entry.clone();
                move |store| store.set_upload_folder_job_target(&account, &job_id, Some(&entry))
            })
            .await;
        if written.is_err() {
            self.stop_job(&job_id, "storage_failed").await;
            return;
        }
        if let Some(job) = self.folder_jobs.get_mut(&job_id) {
            job.record.target = Some(entry.clone());
            job.listings.clear();
        }
        for (id, _) in self
            .job_of_task
            .iter()
            .filter(|(_, owner)| *owner == &job_id)
        {
            if let Some(upload) = self
                .tasks
                .get_mut(id)
                .and_then(|runtime| runtime.upload.as_mut())
            {
                upload.target = Some(entry.clone());
            }
        }
        if self.resume_folder_job(&job_id).await.is_err() {
            self.stop_job(&job_id, "storage_failed").await;
        }
        self.mark_job_dirty(&job_id);
        self.after_job_file().await;
    }
}

async fn recreate(
    assembly: &UploadAssembly,
    session: &str,
    job_id: &str,
    parent: Option<EntryId>,
    name: String,
) -> Result<EntryId, DomainError> {
    let request = format!("folder-recreate-{job_id}");
    match assembly
        .drive
        .create_folder(session, &request, parent.clone(), name.clone())
        .await?
    {
        FolderCreateOutcome::Created(entry) => return Ok(entry.id),
        FolderCreateOutcome::NameConflict { .. } => {}
    }
    let mut cursor = None;
    for _ in 0..crate::limits::DISCOVERY_MAX_PAGES {
        let page = assembly
            .drive
            .list_folders(session, parent.clone(), cursor)
            .await?;
        if let Some(entry) = page
            .items
            .into_iter()
            .find(|entry| entry.kind == EntryKind::Folder && entry.name == name)
        {
            return Ok(entry.id);
        }
        let Some(next) = page.next_cursor else { break };
        cursor = Some(next);
    }
    Err(DomainError::OutcomeUnknown)
}

use super::{pictures::PicturePass, *};
use crate::{
    collections::works::{Picture, standing_cover},
    library::nfo,
    transfers::sanitize_segment,
};
use WriteOpStep::*;
use mypikpak_domain::drive::is_internal_staging_name;
use std::collections::{BTreeMap, HashSet};

const COVER_NAME: &str = "fanart.jpg";

pub(super) fn temp(file: &WriteFile) -> Result<String, DomainError> {
    if file.sha1.len() != 40 || !file.sha1.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(DomainError::InvalidInput);
    }
    Ok(format!(".{}.mpk-{}.tmp", file.name, &file.sha1[..12]))
}
pub(super) fn named<'a>(entries: &'a [CloudEntry], name: &str) -> Option<&'a CloudEntry> {
    entries.iter().find(|v| v.name.eq_ignore_ascii_case(name))
}
/// The write made this file; an avatar that was there before is only referred
/// to and has no content of its own.
pub(super) fn is_new(file: &WriteFile) -> bool {
    !file.sha1.is_empty()
}
/// The temporary names in `folder` that these operations still need.
pub(super) fn owned_names(ops: &[WriteOp], folder: &str) -> HashSet<String> {
    ops.iter()
        .flat_map(|op| &op.payload.files)
        .filter(|file| file.folder_id == folder)
        .filter_map(|file| temp(file).ok())
        .collect()
}
impl Runner<'_> {
    /// FB-20: `.mpk-*.tmp` names that belong to an incomplete write op in this
    /// folder are resumable and must stay; any other staging name is an orphan.
    fn owned_staging(&self, folder: &str) -> Result<HashSet<String>, DomainError> {
        let ops = self.service.store.list_incomplete(&self.account)?;
        Ok(owned_names(&ops, folder))
    }
    async fn cleanup_stale_staging(
        &self,
        folder: &str,
        entries: Vec<CloudEntry>,
    ) -> Result<Vec<CloudEntry>, DomainError> {
        let owned = self.owned_staging(folder)?;
        let mut kept = Vec::with_capacity(entries.len());
        for entry in entries {
            if !entry.folder
                && is_internal_staging_name(&entry.name)
                && !owned.contains(&entry.name)
            {
                self.fence()?;
                // Best effort: a failed trash never fails the listing or the write.
                let _ = self.ports.cloud.trash(self.session, &entry.id).await;
                continue;
            }
            kept.push(entry);
        }
        Ok(kept)
    }
    async fn list(&self, folder: &str) -> Result<Vec<CloudEntry>, DomainError> {
        self.fence()?;
        let entries = self.ports.cloud.list(self.session, folder).await?;
        self.cleanup_stale_staging(folder, entries).await
    }
    pub(super) async fn cleanup_after_failure(&self, op: &WriteOp) {
        let mut folders = vec![op.folder_id.clone()];
        for file in &op.payload.files {
            if !folders.contains(&file.folder_id) {
                folders.push(file.folder_id.clone());
            }
        }
        for folder in folders {
            // Best effort: network/session failures end the cleanup pass quietly.
            let _ = self.list(&folder).await;
        }
    }
    async fn folder(&self, parent: &str, name: &str) -> Result<String, DomainError> {
        let rows = self.list(parent).await?;
        if let Some(existing) = named(&rows, name) {
            if !existing.folder {
                return Err(DomainError::RequestConflict);
            }
            return Ok(existing.id.clone());
        }
        self.fence()?;
        self.ports
            .cloud
            .create_folder(self.session, parent, name)
            .await
    }
    async fn organize(&self, op: &mut WriteOp) -> Result<(), DomainError> {
        let Some(video) = op.payload.video_id.clone() else {
            return Ok(());
        };
        if op.folder_id == op.payload.root_id {
            op.folder_id = self
                .folder(&op.payload.root_id, &op.payload.candidate.metadata.code)
                .await?;
            self.save(op).await?;
        }
        if !self
            .list(&op.folder_id)
            .await?
            .iter()
            .any(|v| v.id == video)
        {
            self.fence()?;
            self.ports
                .cloud
                .move_video(self.session, &video, &op.folder_id)
                .await?;
        }
        Ok(())
    }
    async fn stage(
        &self,
        folder: &str,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<WriteFile, DomainError> {
        let sha1 = self
            .ports
            .staging
            .stage(name, bytes)
            .await?
            .to_ascii_lowercase();
        Ok(WriteFile {
            sha1,
            name: name.into(),
            folder_id: folder.into(),
            ..Default::default()
        })
    }
    async fn prepare(&self, op: &mut WriteOp) -> Result<(), DomainError> {
        let entries = self.list(&op.folder_id).await?;
        let hints = self
            .service
            .store
            .cover_hints(&self.account, &op.folder_id)?;
        let p = &mut op.payload;
        let mut m = p.candidate.metadata.clone();
        if p.video_id.is_some() {
            match self
                .service
                .store
                .work_metadata(&self.account, &op.folder_id)
            {
                Ok(mut destination) => {
                    let removed = self
                        .service
                        .store
                        .list_removed_values(&self.account, &op.folder_id)?;
                    crate::library::merge::additive(&mut destination, &m, &removed);
                    destination.fanart = m.fanart;
                    m = destination;
                    p.candidate.metadata = m.clone();
                }
                Err(DomainError::DriveNotFound) => {}
                Err(e) => return Err(e),
            }
        }
        let mut files = vec![];
        // A folder that the write has just made or found has the code as its name.
        let folder_name = hints.folder_name.as_deref().unwrap_or(&m.code);
        let present = entries
            .iter()
            .filter(|entry| !entry.folder)
            .map(|entry| Picture {
                id: &entry.id,
                name: &entry.name,
                width: entry.width,
                height: entry.height,
            })
            .collect::<Vec<_>>();
        let standing = standing_cover(folder_name, &present, hints.chosen.as_deref());
        let existing = standing.is_some() || named(&entries, COVER_NAME).is_some();
        let write_cover = p.candidate.cover.has_picture() && (!existing || may_replace_cover(p));
        let mut cover_staged = false;
        let mut pictures = PicturePass::new(&mut p.failed_pictures);
        if write_cover && let Some(bytes) = self.picture(&mut pictures, &m.fanart).await? {
            files.push(self.stage(&op.folder_id, COVER_NAME, bytes).await?);
            cover_staged = true;
        }
        // One with the name `fanart.jpg` is moved and recorded by `finalize`.
        // Where the wall shows another picture of this folder, it is open which one is the cover: none is moved.
        let doubt = hints.shown.as_ref().is_some_and(|shown| {
            standing.is_none_or(|cover| cover.id != shown.id)
                && present.iter().any(|picture| picture.id == shown.id)
        });
        let old_cover = standing
            .filter(|cover| cover_staged && !doubt && !cover.name.eq_ignore_ascii_case(COVER_NAME))
            .map(|cover| OldCover {
                id: cover.id.to_owned(),
                name: cover.name.to_owned(),
            });
        m.fanart = if cover_staged {
            COVER_NAME.into()
        } else {
            let kept = standing.map(|cover| cover.name);
            kept.or(existing.then_some(COVER_NAME))
                .unwrap_or_default()
                .to_owned()
        };
        m.landscape.clone_from(&m.fanart);
        self.add_missing_actor_photos(&mut m).await?;
        let mut actors = None;
        let mut thumbs = BTreeMap::new();
        for (actor, url) in std::mem::take(&mut m.actor_thumbs) {
            let safe = sanitize_segment(&actor).ok_or(DomainError::InvalidInput)?;
            let name = format!("{safe}.jpg");
            let cached = self
                .service
                .store
                .find_actor_avatar(&self.account, &actor)?;
            if cached.is_none() {
                if actors.is_none() {
                    let dir = self.folder(&p.root_id, ".actors").await?;
                    let rows = self.list(&dir).await?;
                    actors = Some((dir, rows));
                }
                let Some((dir, rows)) = actors.as_ref() else {
                    return Err(DomainError::StorageFailed);
                };
                let mut file = if let Some(existing) = named(rows, &name) {
                    if existing.folder {
                        return Err(DomainError::RequestConflict);
                    }
                    WriteFile {
                        name: name.clone(),
                        folder_id: dir.clone(),
                        entry_id: Some(existing.id.clone()),
                        ..Default::default()
                    }
                } else if let Some(bytes) = if url.starts_with("https://c0.jdbstatic.com/avatars/")
                {
                    match self.service.photo_jobs.get() {
                        Some(jobs) => jobs.source_slot().fetch(&url).await.ok(),
                        None => None,
                    }
                } else {
                    self.picture(&mut pictures, &url).await?
                } {
                    self.stage(dir, &name, bytes).await?
                } else {
                    continue;
                };
                file.actor = Some(actor.clone());
                files.push(file);
            }
            thumbs.insert(actor, format!("../.actors/{name}"));
        }
        pictures.finish()?;
        m.actor_thumbs = thumbs;
        files.insert(
            0,
            self.stage(&op.folder_id, "movie.nfo", nfo::encode(&m))
                .await?,
        );
        p.files = files;
        p.prepared = true;
        p.records_replaced = true;
        p.old_cover = old_cover;
        self.save(op).await
    }
    async fn upload(&self, op: &mut WriteOp, i: usize) -> Result<(), DomainError> {
        let file = &op.payload.files[i];
        if file.entry_id.is_some() {
            return Ok(());
        }
        let name = temp(file)?;
        let rows = self.list(&file.folder_id).await?;
        if let Some(found) = named(&rows, &name) {
            if found.folder || !found.sha1.eq_ignore_ascii_case(&file.sha1) {
                return Err(DomainError::RequestConflict);
            }
            op.payload.files[i].entry_id = Some(found.id.clone());
            return self.save(op).await;
        }
        op.attempt = op.attempt.checked_add(1).ok_or(DomainError::InvalidInput)?;
        let request = format!(
            "{}{}:upload:{}",
            crate::library::LIBRARY_REQUEST_PREFIX,
            op.op_id,
            op.attempt
        );
        if request.len() > 64 || !request.is_ascii() {
            return Err(DomainError::InvalidInput);
        }
        op.payload.files[i].request_id = Some(request.clone());
        self.save(op).await?;
        let file = &op.payload.files[i];
        let outcome = super::upload_one::enqueue_and_wait(
            self.ports.staging.as_ref(),
            self.ports.cloud.as_ref(),
            &self.account,
            self.session,
            Some(&file.folder_id),
            &file.name,
            &name,
            &file.sha1,
            &request,
            &|| self.fence(),
        )
        .await?;
        let entry = match outcome {
            UploadOutcome::Completed {
                entry_id,
                final_name,
            } if final_name == name => entry_id,
            UploadOutcome::Failed { code } => {
                let error =
                    crate::transfers::quota_error(Some(&code)).unwrap_or(DomainError::FileFailed);
                op.error_code = Some(code);
                return Err(error);
            }
            UploadOutcome::Cancelled => return Err(DomainError::Cancelled),
            UploadOutcome::Pending => return Err(DomainError::OutcomeUnknown),
            _ => return Err(DomainError::RequestConflict),
        };
        op.payload.files[i].entry_id = Some(entry);
        self.save(op).await
    }
    async fn finalize(&self, op: &mut WriteOp, i: usize) -> Result<(), DomainError> {
        let file = &op.payload.files[i];
        if !is_new(file) {
            return Ok(());
        }
        let id = file.entry_id.as_ref().ok_or(DomainError::InvalidInput)?;
        let rows = self.list(&file.folder_id).await?;
        let current = rows.iter().find(|v| &v.id == id);
        if current.is_some_and(|v| v.name == file.name) {
            return Ok(());
        }
        if file.actor.is_some()
            && let Some(taken) = named(&rows, &file.name).cloned()
        {
            return self.use_existing_picture(op, i, taken, rows).await;
        }
        let current = current.ok_or(DomainError::DriveNotFound)?;
        if current.name != temp(file)? || current.folder {
            return Err(DomainError::RequestConflict);
        }
        if let Some(old) = named(&rows, &file.name) {
            if old.folder
                || op.step != Replace
                || (file.name == COVER_NAME && !may_replace_cover(&op.payload))
            {
                return Err(DomainError::RequestConflict);
            }
            op.payload.files[i].replaces = Some(old.id.clone());
            self.save(op).await?;
            self.fence()?;
            self.ports.cloud.trash(self.session, &old.id).await?;
        } else if op.step == Rename {
            self.fence()?;
            self.ports
                .cloud
                .rename(self.session, id, &file.name)
                .await?;
        }
        Ok(())
    }
    /// LC-80: a stop before this leaves both covers, one after it the new one.
    /// An old cover that is gone from the folder counts as moved.
    async fn retire_old_cover(&self, op: &WriteOp) -> Result<(), DomainError> {
        let Some(old) = &op.payload.old_cover else {
            return Ok(());
        };
        let rows = self.list(&op.folder_id).await?;
        let stands = |id: &str, name: &str| {
            rows.iter()
                .any(|row| !row.folder && row.id == id && row.name == name)
        };
        let files = &op.payload.files;
        let new_stands = files
            .iter()
            .filter(|file| file.name == COVER_NAME && file.actor.is_none())
            .filter_map(|file| file.entry_id.as_deref())
            .any(|id| stands(id, COVER_NAME));
        if !new_stands {
            return Err(DomainError::RequestConflict);
        }
        let own = files
            .iter()
            .any(|file| file.entry_id.as_ref() == Some(&old.id));
        if own || !stands(&old.id, &old.name) {
            return Ok(());
        }
        self.fence()?;
        self.ports.cloud.trash(self.session, &old.id).await
    }
    /// Another work has written the picture of this actor meanwhile. Its file
    /// is used like one that was there before the write; the own upload goes
    /// to the trash unless another operation still needs it.
    async fn use_existing_picture(
        &self,
        op: &mut WriteOp,
        i: usize,
        taken: CloudEntry,
        rows: Vec<CloudEntry>,
    ) -> Result<(), DomainError> {
        if taken.folder {
            return Err(DomainError::RequestConflict);
        }
        let file = &mut op.payload.files[i];
        let folder = file.folder_id.clone();
        *file = WriteFile {
            name: std::mem::take(&mut file.name),
            folder_id: folder.clone(),
            entry_id: Some(taken.id),
            actor: file.actor.take(),
            ..Default::default()
        };
        self.save(op).await?;
        self.cleanup_stale_staging(&folder, rows).await?;
        Ok(())
    }
    pub(super) async fn advance(&self, op: &mut WriteOp) -> Result<WriteOpStep, DomainError> {
        self.fence()?;
        match op.step {
            Organize => {
                self.organize(op).await?;
                Ok(Upload)
            }
            Upload => {
                if !op.payload.prepared {
                    self.prepare(op).await?;
                }
                for i in 0..op.payload.files.len() {
                    self.upload(op, i).await?;
                }
                Ok(Replace)
            }
            Replace | Rename => {
                for i in 0..op.payload.files.len() {
                    self.finalize(op, i).await?;
                }
                if op.step == Replace {
                    return Ok(Rename);
                }
                self.retire_old_cover(op).await?;
                Ok(Commit)
            }
            Commit => {
                op.updated_at = self.service.store.now_ms();
                let store = std::sync::Arc::clone(&self.service.store);
                let op_for_write = op.clone();
                self.service
                    .session
                    .with_committed_write(self.session, Some(self.epoch), move |a| {
                        store.commit_work_metadata(a, &op_for_write)
                    })
                    .await?;
                Ok(Done)
            }
            Done => Ok(Done),
            Failed => Err(DomainError::InvalidInput),
        }
    }
}

/// COV-2 e: 覆盖已有封面 never applies to a marked JavDB cover.
fn may_replace_cover(payload: &WriteOpPayload) -> bool {
    payload.overwrite_cover && payload.candidate.cover != CoverSource::JavDbMarked
}

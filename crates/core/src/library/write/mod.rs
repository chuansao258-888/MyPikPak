pub mod resume;
mod steps;
pub(crate) mod upload_one;
use super::{LibraryService, PreviewQueue, ports::*};
use mypikpak_domain::{error::DomainError, library::*};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

pub struct WritePorts {
    pub staging: Arc<dyn StagingPort>,
    pub cloud: Arc<dyn CloudWritePort>,
    pub queue: Arc<PreviewQueue>,
    pub events: UnboundedSender<WriteProgressEvent>,
}
struct Runner<'a> {
    service: &'a LibraryService,
    session: &'a str,
    account: String,
    epoch: u64,
    ports: &'a WritePorts,
    job: &'a str,
}
impl Runner<'_> {
    fn fence(&self) -> Result<(), DomainError> {
        self.service
            .refence(self.session, self.epoch, &self.account)
    }
    async fn save(&self, op: &mut WriteOp) -> Result<(), DomainError> {
        op.updated_at = self.service.store.now_ms();
        let store = Arc::clone(&self.service.store);
        let account = self.account.clone();
        let op = op.clone();
        crate::shared::store_call::store_call(move || store.upsert_write_op(&account, &op)).await
    }
    fn emit(&self, op: &WriteOp) {
        let _ = self.ports.events.send(WriteProgressEvent {
            session_id: self.session.into(),
            job_id: self.job.into(),
            op_id: op.op_id.clone(),
            folder_id: op.folder_id.clone(),
            step: op.step,
            error_code: op.error_code.clone(),
        });
    }
    async fn run(&self, mut op: WriteOp) -> Result<(), DomainError> {
        op.error_code = None;
        loop {
            self.emit(&op);
            let result = self.advance(&mut op).await;
            match result {
                Ok(WriteOpStep::Done) => {
                    op.step = WriteOpStep::Done;
                    self.emit(&op);
                    return Ok(());
                }
                Ok(step) => {
                    op.step = step;
                    self.save(&mut op).await?;
                }
                Err(e) => {
                    op.error_code
                        .get_or_insert_with(|| crate::transfers::stable_code(e).to_owned());
                    self.save(&mut op).await?;
                    self.emit(&op);
                    self.cleanup_after_failure(&op).await;
                    return Err(e);
                }
            }
        }
    }
}

impl LibraryService {
    pub fn write_ops_list(&self, expected: &str) -> Result<Vec<WriteOp>, DomainError> {
        let (epoch, a) = self.account_epoch(expected)?;
        let ops = self.store.list_incomplete(&a)?;
        self.refence(expected, epoch, &a)?;
        Ok(ops)
    }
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
        // A failed rename can leave a mix of final files and temporary
        // uploads. Never recycle a final name or a pre-existing avatar.
        for file in op.payload.files.iter().filter(|f| f.request_id.is_some()) {
            let temp = steps::temp(file)?;
            self.refence(expected, epoch, &account)?;
            let entries = cloud.list(expected, &file.folder_id).await?;
            if let Some(entry) = entries.iter().find(|entry| {
                !entry.folder
                    && entry.name == temp
                    && file.entry_id.as_ref().is_none_or(|id| id == &entry.id)
                    && entry.sha1.eq_ignore_ascii_case(&file.sha1)
            }) {
                self.refence(expected, epoch, &account)?;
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
    pub async fn write_retry(
        &self,
        expected: &str,
        id: &str,
        ports: &WritePorts,
    ) -> Result<(), DomainError> {
        let _lock = self.writes.lock().await;
        let (epoch, account) = self.account_epoch(expected)?;
        let op = self
            .store
            .get_write_op(&account, id)?
            .ok_or(DomainError::OperationNotFound)?;
        if op.step == WriteOpStep::Done {
            return Ok(());
        }
        Runner {
            service: self,
            session: expected,
            account,
            epoch,
            ports,
            job: id,
        }
        .run(op)
        .await
    }
    pub async fn commit(
        &self,
        expected: &str,
        job: &str,
        folders: &[String],
        overwrite_cover: bool,
        with_subtitles: bool,
        ports: &WritePorts,
    ) -> Result<Vec<String>, DomainError> {
        let _lock = self.writes.lock().await;
        let (epoch, account) = self.account_epoch(expected)?;
        if folders.is_empty()
            || folders.len() > 500
            || folders
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != folders.len()
        {
            return Err(DomainError::InvalidInput);
        }
        let pending = self.store.list_incomplete(&account)?;
        if pending.iter().any(|o| {
            folders.contains(&o.folder_id)
                || o.payload.video_id.is_some() && folders.contains(&o.payload.root_id)
        }) {
            return Err(DomainError::RequestConflict);
        }
        let candidates = self.jobs.take(expected, job, folders)?;
        let runner = Runner {
            service: self,
            session: expected,
            account,
            epoch,
            ports,
            job,
        };
        let mut ops = vec![];
        for (folder, mut candidate) in folders.iter().zip(candidates) {
            let (root_id, video_id) = self.store.write_target(&runner.account, folder)?;
            let mut current = self.store.work_metadata(&runner.account, folder)?;
            if current.code != candidate.metadata.code {
                return Err(DomainError::SourceChanged);
            }
            let removed = self.store.list_removed_values(&runner.account, folder)?;
            super::merge::additive(&mut current, &candidate.metadata, &removed);
            current.fanart = candidate.metadata.fanart;
            current.actor_thumbs.retain(|_, url| {
                url.starts_with("https://awsimgsrc.dmm.co.jp/") && !url.contains(['?', '#'])
            });
            candidate.metadata = current;
            let id_seed = format!("{job}:{epoch}:{folder}:{}", self.store.now_ms());
            let op = WriteOp {
                op_id: crate::shared::ids::new_id(id_seed.as_bytes()),
                folder_id: folder.clone(),
                attempt: 0,
                step: WriteOpStep::Organize,
                error_code: None,
                updated_at: self.store.now_ms(),
                payload: WriteOpPayload {
                    root_id,
                    video_id,
                    candidate,
                    overwrite_cover,
                    files: vec![],
                    prepared: false,
                    nfo_only: false,
                },
            };
            let store = Arc::clone(&self.store);
            let op_for_write = op.clone();
            self.session
                .with_committed_write(expected, Some(epoch), move |a| {
                    store.upsert_write_op(a, &op_for_write)
                })
                .await?;
            ops.push(op);
        }
        let mut ids = vec![];
        let mut succeeded = vec![];
        let mut error = None;
        for op in ops {
            ids.push(op.op_id.clone());
            let op_id = op.op_id.clone();
            let result = runner.run(op).await;
            if result.is_ok() {
                succeeded.push(op_id);
            }
            error = error.or(result.err());
            runner.fence()?;
        }
        // SCRX R1: queue subtitles only for works whose metadata write landed,
        // using the final folder (Organize may have moved a loose video).
        if with_subtitles && !succeeded.is_empty() {
            let mut subtitled = vec![];
            for op_id in &succeeded {
                if let Some(op) = self.store.get_write_op(&runner.account, op_id)? {
                    subtitled.push(op.folder_id);
                }
            }
            if !subtitled.is_empty() {
                let queued = self.subtitle_enqueue_async(expected, &subtitled).await;
                if let Err(queued) = queued
                    && error.is_none()
                {
                    return Err(queued);
                }
            }
        }
        error.map_or(Ok(ids), Err)
    }
}

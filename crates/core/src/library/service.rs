use super::{LibraryStore, WorksPage, ports::MainVideo};
use crate::session::SessionService;
use mypikpak_domain::{
    error::DomainError,
    library::{EntityPage, EntitySort, FacetFilter, FacetValue, LibraryRoot, WorkDetail, WorkSort},
};
use std::sync::{Arc, OnceLock};

pub struct LibraryService {
    pub(super) terminal: Arc<super::terminal::TerminalReports>,
    pub(super) jobs: super::jobs::Jobs,
    pub(super) writes: Arc<tokio::sync::Mutex<()>>,
    pub(super) import_lock: tokio::sync::Mutex<()>,
    pub(super) session: Arc<SessionService>,
    pub(super) store: Arc<dyn LibraryStore>,
    /// SCRX R2: wakes the background subtitle worker on new work.
    pub(super) subtitle_wake: Arc<tokio::sync::Notify>,
    pub(super) subtitle_events: std::sync::Mutex<Option<super::subtitle::SubtitleEventSink>>,
    pub(super) tasks: crate::shared::tasks::TaskRegistry,
    pub(super) photo_jobs: OnceLock<Arc<super::photos::PhotoJobs>>,
    pub(super) organize_state: super::organize::OrganizeState,
    sync: OnceLock<Arc<super::LibrarySyncQueue>>,
}

impl LibraryService {
    pub fn new(session: Arc<SessionService>, store: Arc<dyn LibraryStore>) -> Self {
        Self {
            session,
            store,
            terminal: Default::default(),
            jobs: Default::default(),
            writes: Arc::new(tokio::sync::Mutex::new(())),
            import_lock: Default::default(),
            subtitle_wake: Default::default(),
            subtitle_events: Default::default(),
            tasks: crate::shared::tasks::TaskRegistry::default(),
            photo_jobs: OnceLock::new(),
            organize_state: Default::default(),
            sync: OnceLock::new(),
        }
    }
    pub fn observe_terminal(
        &self,
    ) -> tokio::sync::mpsc::UnboundedReceiver<mypikpak_domain::settings::TerminalEvent> {
        self.terminal.subscribe()
    }
    pub fn attach_sync_queue(&self, queue: Arc<super::LibrarySyncQueue>) {
        let _ = self.sync.set(queue);
    }
    pub fn attach_organize_cloud(&self, cloud: Arc<dyn super::organize::OrganizeCloud>) {
        self.organize_state.attach_cloud(cloud);
    }
    pub(super) fn account_epoch(&self, expected: &str) -> Result<(u64, String), DomainError> {
        self.session
            .with_committed_account(expected, None, |epoch, account| {
                Ok((epoch, account.to_string()))
            })
    }
    pub(super) fn refence(
        &self,
        expected: &str,
        epoch: u64,
        account: &str,
    ) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected, Some(epoch), |_, current| {
                if current == account {
                    Ok(())
                } else {
                    Err(DomainError::SessionChanged)
                }
            })
    }
    pub fn roots(&self, expected: &str) -> Result<Vec<LibraryRoot>, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self.store.roots(&account)?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }
    pub fn import_roots(
        &self,
        expected: &str,
        ids: &[String],
        now: i64,
    ) -> Result<(usize, usize, usize), DomainError> {
        if ids.is_empty() || ids.len() > 100 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self.store.import_roots(&account, ids, now)?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }
    pub fn request_sync(&self, expected: &str) -> Result<(), DomainError> {
        let (_, account) = self.account_epoch(expected)?;
        let queue = self.sync.get().ok_or(DomainError::StorageFailed)?;
        queue.enqueue_full(
            &account,
            &std::collections::BTreeSet::from([expected.to_owned()]),
        );
        Ok(())
    }
    /// LIB-B70: discovery looks at these folders again.
    pub(super) fn request_parents_sync(&self, account: &str, folder_ids: &[String]) {
        if let Some(queue) = self.sync.get() {
            queue.enqueue_parents(account, folder_ids);
        }
    }
    pub fn merge_count(&self, expected: &str, ids: &[String]) -> Result<u32, DomainError> {
        if ids.len() > 100 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let count = self.store.merge_count(&account, ids)?;
        self.refence(expected, epoch, &account)?;
        Ok(count)
    }
    pub fn remove_root(&self, expected: &str, id: &str) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        self.store.remove_root(&account, id)?;
        self.refence(expected, epoch, &account)
    }
    pub fn roots_contains(
        &self,
        expected: &str,
        ids: &[String],
    ) -> Result<Vec<String>, DomainError> {
        if ids.len() > 500 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self.store.roots_contains(&account, ids)?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }
    pub fn works_page(
        &self,
        expected: &str,
        filter: &FacetFilter,
        sort: WorkSort,
        after: Option<&str>,
        limit: u32,
    ) -> Result<WorksPage, DomainError> {
        if limit == 0 || limit > 96 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self
            .store
            .works_page(&account, filter, sort, after, limit)?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }
    pub fn facets(
        &self,
        expected: &str,
        filter: &FacetFilter,
        kind: &str,
        query: Option<&str>,
        limit: u32,
    ) -> Result<Vec<FacetValue>, DomainError> {
        if limit == 0 || limit > 200 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self.store.facets(&account, filter, kind, query, limit)?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }
    pub fn entities_page(
        &self,
        expected: &str,
        kind: &str,
        sort: &str,
        cursor: Option<&str>,
        query: Option<&str>,
        limit: u32,
    ) -> Result<EntityPage, DomainError> {
        if !matches!(
            kind,
            "actor" | "series" | "studio" | "label" | "director" | "tag"
        ) || !matches!(sort, "count" | "name")
            || limit == 0
            || limit > 500
        {
            return Err(DomainError::InvalidInput);
        }
        let sort = if sort == "name" {
            EntitySort::Name
        } else {
            EntitySort::Count
        };
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self
            .store
            .entities_page(&account, kind, sort, cursor, query, limit)?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }

    pub fn work_detail(&self, expected: &str, folder_id: &str) -> Result<WorkDetail, DomainError> {
        if folder_id.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self.store.work_detail(&account, folder_id)?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }

    pub fn main_video(
        &self,
        expected: &str,
        folder_id: &str,
    ) -> Result<Option<MainVideo>, DomainError> {
        if folder_id.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self.store.main_video(&account, folder_id)?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }

    /// L31: one batch read for the tag dialog instead of one invoke per work.
    pub fn work_details(
        &self,
        expected: &str,
        folder_ids: &[String],
    ) -> Result<Vec<WorkDetail>, DomainError> {
        if folder_ids.is_empty() || folder_ids.len() > 500 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self.store.work_details(&account, folder_ids)?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }

    pub fn set_manual_code(
        &self,
        expected: &str,
        folder: &str,
        code: Option<&str>,
        now: i64,
    ) -> Result<(), DomainError> {
        let code = validated_manual_code(code)?;
        let (epoch, account) = self.account_epoch(expected)?;
        self.store
            .set_manual_code(&account, folder, code.as_deref(), now)?;
        self.refence(expected, epoch, &account)
    }
    pub fn sync_now(&self, expected: &str) -> Result<super::SyncStats, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self.store.sync_now(&account)?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }
}

/// LC-40: trims a manual code, maps an empty value back to the automatic code,
/// and refuses over-long, separator/control-only or alphanumeric-less input.
fn validated_manual_code(code: Option<&str>) -> Result<Option<String>, DomainError> {
    let Some(trimmed) = code.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if trimmed.chars().count() > crate::limits::LIBRARY_MANUAL_CODE_MAX_CHARS
        || trimmed.chars().any(char::is_control)
        || trimmed.contains(['/', '\\'])
        || !trimmed
            .chars()
            .any(|character| character.is_ascii_alphanumeric())
    {
        return Err(DomainError::InvalidInput);
    }
    Ok(Some(trimmed.to_owned()))
}

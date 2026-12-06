mod cover;
mod subtitle_pair;
mod summary;

pub use cover::{Cover, CoverSource, choose_cover, is_cover_image, score_cover};
pub use subtitle_pair::{pair_subtitles, subtitle_stem};
pub use summary::{
    WorkCoverage, WorkDetail, WorkHistory, WorkProgress, WorkProgressSource, WorkRead, WorkStore,
    WorkSummary, WorkVideo,
};

use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
};
use std::{collections::HashMap, sync::Arc};

pub const SUMMARY_FOLDER_LIMIT: usize = 500;
pub const SUMMARY_CHILD_LIMIT: usize = 200;

/// Reads HS-03's server resume cache (no local play-history store).
pub struct HistoryProgressSource(pub Arc<crate::playback::HistoryService>);
impl WorkProgressSource for HistoryProgressSource {
    fn progress(&self, account: &str, entry_ids: &[EntryId]) -> HashMap<EntryId, (u64, u64, i64)> {
        self.0.progress_snapshot(account, entry_ids)
    }
}

pub struct EmptyWorkProgressSource;
impl WorkProgressSource for EmptyWorkProgressSource {
    fn progress(
        &self,
        _account: &str,
        _entry_ids: &[EntryId],
    ) -> HashMap<EntryId, (u64, u64, i64)> {
        HashMap::new()
    }
}

pub struct WorkService {
    store: Arc<dyn WorkStore>,
    progress: Arc<dyn WorkProgressSource>,
}

impl WorkService {
    pub fn new(store: Arc<dyn WorkStore>, progress: Arc<dyn WorkProgressSource>) -> Self {
        Self { store, progress }
    }

    pub fn summaries(
        &self,
        account: &str,
        folder_ids: &[String],
    ) -> Result<Vec<WorkSummary>, DomainError> {
        if folder_ids.is_empty() || folder_ids.len() > SUMMARY_FOLDER_LIMIT {
            return Err(DomainError::InvalidInput);
        }
        let mut seen = std::collections::HashSet::with_capacity(folder_ids.len());
        if folder_ids
            .iter()
            .any(|id| id.trim().is_empty() || !seen.insert(id))
        {
            return Err(DomainError::InvalidInput);
        }
        let reads = self.store.read_works(account, folder_ids, false)?;
        let video_ids = reads
            .iter()
            .flat_map(|read| read.children.iter())
            .filter(|entry| entry.category == EntryCategory::Video)
            .map(|entry| entry.id.clone())
            .collect::<Vec<_>>();
        let progress = self.progress.progress(account, &video_ids);
        Ok(reads
            .into_iter()
            .map(|read| summary::make_summary(read, &progress))
            .collect())
    }

    pub fn detail(&self, account: &str, folder_id: &str) -> Result<WorkDetail, DomainError> {
        if folder_id.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let mut reads = self
            .store
            .read_works(account, &[folder_id.to_owned()], true)?;
        let read = reads.pop().ok_or(DomainError::StorageFailed)?;
        let ids = read
            .children
            .iter()
            .filter(|entry| entry.category == EntryCategory::Video)
            .map(|entry| entry.id.clone())
            .collect::<Vec<_>>();
        let progress = self.progress.progress(account, &ids);
        Ok(summary::make_detail(read, &progress))
    }

    pub fn set_cover(
        &self,
        account: &str,
        folder_id: &str,
        image_id: Option<&str>,
    ) -> Result<Option<Cover>, DomainError> {
        if folder_id.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        if let Some(image_id) = image_id {
            let read = self
                .store
                .read_works(account, &[folder_id.to_owned()], true)?;
            let child = read
                .first()
                .and_then(|folder| folder.children.iter().find(|entry| entry.id.0 == image_id));
            if !child.is_some_and(is_cover_image) {
                return Err(DomainError::InvalidInput);
            }
        }
        self.store.set_manual_cover(account, folder_id, image_id)?;
        let read = self
            .store
            .read_works(account, &[folder_id.to_owned()], true)?;
        let read = read.into_iter().next().ok_or(DomainError::StorageFailed)?;
        let cover = choose_cover(
            &read.folder_name,
            &read.children,
            read.manual_cover.as_deref(),
        );
        Ok((cover.source != CoverSource::None).then_some(cover))
    }
}

#[cfg(test)]
mod tests;

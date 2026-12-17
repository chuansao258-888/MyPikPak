use super::summary;
use super::{
    Cover, CoverSource, WorkDetail, WorkProgressSource, WorkStore, WorkSummary, choose_cover,
    is_cover_image,
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub const SUMMARY_FOLDER_LIMIT: usize = mypikpak_domain::limits::API_PAGE_SCAN_ITEMS as usize;
use crate::limits::MAX_RECURSIVE_COVER_DEPTH;
use crate::limits::MAX_SUBFOLDERS_PER_NODE;
pub use crate::limits::SUMMARY_CHILD_LIMIT;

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
        let mut child_folders_by_idx: Vec<(usize, Vec<String>)> = Vec::new();
        let mut summaries = Vec::with_capacity(reads.len());
        for (idx, read) in reads.into_iter().enumerate() {
            let subfolders: Vec<String> = read
                .children
                .iter()
                .filter(|entry| entry.kind == mypikpak_domain::drive::EntryKind::Folder)
                .take(MAX_SUBFOLDERS_PER_NODE)
                .map(|entry| entry.id.0.clone())
                .collect();
            let item = summary::make_summary(read, &progress);
            if item.cover.is_none() && !subfolders.is_empty() {
                child_folders_by_idx.push((idx, subfolders));
            }
            summaries.push(item);
        }
        self.fill_recursive_covers(account, &mut summaries, child_folders_by_idx)?;
        Ok(summaries)
    }

    /// Walks up to `MAX_RECURSIVE_COVER_DEPTH` subfolder levels in local storage so
    /// container folders (e.g. an actor/series folder inside a collection) inherit
    /// a poster cover from their first descendant work without extra network calls.
    fn fill_recursive_covers(
        &self,
        account: &str,
        summaries: &mut [WorkSummary],
        mut pending: Vec<(usize, Vec<String>)>,
    ) -> Result<(), DomainError> {
        let mut visited: HashSet<String> = summaries.iter().map(|s| s.folder_id.clone()).collect();
        for _ in 0..MAX_RECURSIVE_COVER_DEPTH {
            if pending.is_empty() {
                break;
            }
            let mut batch_ids: Vec<String> = Vec::new();
            let mut waiters: HashMap<String, Vec<usize>> = HashMap::new();
            for (root_idx, folders) in &pending {
                if summaries[*root_idx].cover.is_some() {
                    continue;
                }
                for folder_id in folders {
                    if batch_ids.len() >= SUMMARY_FOLDER_LIMIT && !waiters.contains_key(folder_id) {
                        break;
                    }
                    if visited.insert(folder_id.clone()) {
                        batch_ids.push(folder_id.clone());
                    }
                    if waiters.contains_key(folder_id) || batch_ids.contains(folder_id) {
                        waiters
                            .entry(folder_id.clone())
                            .or_default()
                            .push(*root_idx);
                    }
                }
            }
            if batch_ids.is_empty() {
                break;
            }
            let reads = self.store.read_works(account, &batch_ids, false)?;
            let mut next_pending: HashMap<usize, Vec<String>> = HashMap::new();
            for read in reads {
                let Some(root_indices) = waiters.get(&read.folder_id) else {
                    continue;
                };
                let cover = choose_cover(
                    &read.folder_name,
                    &read.children,
                    read.manual_cover.as_deref(),
                );
                if cover.entry_id.is_some() {
                    for &root_idx in root_indices {
                        if summaries[root_idx].cover.is_none() {
                            summaries[root_idx].cover = Some(cover.clone());
                        }
                    }
                } else {
                    let subfolders: Vec<String> = read
                        .children
                        .iter()
                        .filter(|entry| entry.kind == mypikpak_domain::drive::EntryKind::Folder)
                        .take(MAX_SUBFOLDERS_PER_NODE)
                        .map(|entry| entry.id.0.clone())
                        .collect();
                    if !subfolders.is_empty() {
                        for &root_idx in root_indices {
                            if summaries[root_idx].cover.is_none() {
                                let list = next_pending.entry(root_idx).or_default();
                                if list.len() < MAX_SUBFOLDERS_PER_NODE {
                                    let remain = MAX_SUBFOLDERS_PER_NODE - list.len();
                                    list.extend(subfolders.iter().take(remain).cloned());
                                }
                            }
                        }
                    }
                }
            }
            pending = next_pending
                .into_iter()
                .filter(|(idx, _)| summaries[*idx].cover.is_none())
                .collect();
        }
        Ok(())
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

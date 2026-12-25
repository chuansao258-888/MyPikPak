use super::{GroupEnd, Runner, group_end_for_error};
use crate::library::organize::{OrganizeCloud, OrganizeCloudEntry};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::library::OrganizeJournalEntry;
use std::{collections::HashMap, sync::Arc};
pub(in crate::library::organize) fn in_parent(current: &OrganizeCloudEntry, parent: &str) -> bool {
    current.parent_id.as_deref() == Some(parent)
}

#[derive(Clone)]
pub(in crate::library::organize) enum TargetHead {
    Found(OrganizeCloudEntry),
    Missing,
    Unavailable,
}

// reuse-ignore: per-group target head cache; read_entry is the per-entry read
pub(in crate::library::organize) async fn target_head(
    cloud: &Arc<dyn OrganizeCloud>,
    session: &str,
    target: &str,
    cache: &mut HashMap<String, TargetHead>,
) -> Result<TargetHead, GroupEnd> {
    if let Some(hit) = cache.get(target) {
        return Ok(hit.clone());
    }
    match cloud.entry(session, target).await {
        Ok(Some(entry)) => {
            let head = TargetHead::Found(entry);
            cache.insert(target.to_owned(), head.clone());
            Ok(head)
        }
        Ok(None) => {
            let head = TargetHead::Missing;
            cache.insert(target.to_owned(), head.clone());
            Ok(head)
        }
        Err(error) => {
            if let Some(end) = group_end_for_error(&error) {
                return Err(end);
            }
            Ok(TargetHead::Unavailable)
        }
    }
}

#[derive(Clone)]
pub(in crate::library::organize) enum HeadState {
    Found(OrganizeCloudEntry),
    Gone,
    Failed,
}

pub(super) type ListedParents = HashMap<String, Option<HashMap<String, OrganizeCloudEntry>>>;

impl Runner {
    pub(in crate::library::organize) async fn read_entry_or_end(
        &self,
        entry_id: &str,
    ) -> Result<HeadState, GroupEnd> {
        match self.cloud.entry(&self.session, entry_id).await {
            Ok(Some(current)) => Ok(HeadState::Found(current)),
            Ok(None) => Ok(HeadState::Gone),
            Err(error) => match group_end_for_error(&error) {
                Some(end) => Err(end),
                None => Ok(HeadState::Failed),
            },
        }
    }
}

impl Runner {
    // reuse-ignore: acquires and indexes live heads for either direction
    pub(in crate::library::organize) async fn group_heads(
        &self,
        all: &[OrganizeJournalEntry],
        indices: &[usize],
        undo: bool,
    ) -> Result<HashMap<usize, HeadState>, GroupEnd> {
        let parent_of = |idx: usize| {
            if undo {
                all[idx].intended_parent.as_str()
            } else {
                all[idx].parent_before.as_str()
            }
        };
        let mut heads = HashMap::new();
        let mut listed = ListedParents::new();
        if indices.len() > crate::limits::LIBRARY_ORGANIZE_LIST_THRESHOLD {
            for &idx in indices {
                let parent = parent_of(idx);
                if listed.contains_key(parent) {
                    continue;
                }
                let children = match self.cloud.list_live(&self.session, parent).await {
                    Ok(entries) => Some(
                        entries
                            .into_iter()
                            .map(|entry| (entry.entry_id.clone(), entry))
                            .collect(),
                    ),
                    Err(DomainError::DriveInvalidResponse) => return Err(GroupEnd::Defer),
                    Err(error) => {
                        if let Some(end) = group_end_for_error(&error) {
                            return Err(end);
                        }
                        None
                    }
                };
                listed.insert(parent.to_owned(), children);
            }
        }
        for &idx in indices {
            let id = &all[idx].entry_id;
            let read = match listed.get(parent_of(idx)).and_then(Option::as_ref) {
                Some(children) => match children.get(id) {
                    Some(head) => HeadState::Found(head.clone()),
                    // LIB-B55: only "not in this folder". An undo reads the entry itself: it
                    // may be back already, moved again or deleted.
                    None if undo => continue,
                    None => HeadState::Gone,
                },
                None => self.read_entry_or_end(id).await?,
            };
            heads.insert(idx, read);
        }
        Ok(heads)
    }
}

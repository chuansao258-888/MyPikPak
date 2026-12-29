//! Locate restored files and place them in the requested folder.

use super::{
    service::ShareService,
    state::{LandedFolder, SavedShare},
};
use mypikpak_domain::{
    drive::{BatchItemResult, DriveEntry, EntryId, EntryKind, MutationOutcome},
    error::DomainError,
    share::{SaveTarget, SharedRef, SharedSave},
};

pub const SAVED_SHARES_FOLDER: &str = "Pack From Shared";

pub(super) struct Placement<'a> {
    pub request: &'a str,
    pub target: &'a SaveTarget,
    pub label: String,
    pub name: String,
    pub before: Option<Vec<EntryId>>,
}

impl ShareService {
    async fn landing_id(
        &self,
        session: &str,
        epoch: u64,
    ) -> Result<Option<Option<EntryId>>, DomainError> {
        if let Some(id) = self.scoped(session, Some(epoch), |_, _, state| {
            Ok(state.landing_id.clone())
        })? {
            return Ok(Some(Some(id)));
        }
        let Some(root) = self.observe_target(session, epoch, None).await? else {
            return Ok(None);
        };
        let id = root
            .into_iter()
            .find(|entry| entry.kind == EntryKind::Folder && entry.name == SAVED_SHARES_FOLDER)
            .map(|entry| entry.id);
        if let Some(id) = &id {
            self.scoped(session, Some(epoch), |_, _, state| {
                state.landing_id = Some(id.clone());
                Ok(())
            })?;
        }
        Ok(Some(id))
    }

    pub(in crate::share) async fn observe_landing(
        &self,
        session: &str,
        epoch: u64,
    ) -> Result<Option<Vec<DriveEntry>>, DomainError> {
        match self.landing_id(session, epoch).await? {
            Some(Some(id)) => self.observe_target(session, epoch, Some(id)).await,
            Some(None) => Ok(Some(Vec::new())),
            None => Ok(None),
        }
    }

    // reuse-ignore: the step after ShareService::save, which calls it; it moves what was saved and never saves
    pub(in crate::share) async fn place_saved(
        &self,
        session: &str,
        epoch: u64,
        placement: Placement<'_>,
        saved: SharedSave,
    ) -> Result<SavedShare, DomainError> {
        let Placement {
            request,
            target,
            label,
            name,
            before,
        } = placement;
        let mut landing = self.landing_id(session, epoch).await?.flatten();
        let observed = if before.is_some() {
            self.observe_landing(session, epoch).await?
        } else {
            None
        };
        let ids = created_ids(
            &saved.results,
            &saved.created,
            before.as_deref(),
            observed.as_deref(),
        );
        if let Some(id) = ids.first()
            && let Ok(detail) = self.drive.get_entry(session, id).await
            && let Some(parent) = detail
                .location_path
                .last()
                .and_then(|parent| parent.id.clone())
        {
            landing = Some(parent);
            self.scoped(session, Some(epoch), |_, _, state| {
                state.landing_id = landing.clone();
                Ok(())
            })?;
        }
        let count = saved
            .results
            .iter()
            .filter(|item| item.outcome == MutationOutcome::Succeeded)
            .count();

        let destination = match target {
            SaveTarget::Landing => None,
            SaveTarget::Root => Some(None),
            SaveTarget::Folder(id) if Some(id) == landing.as_ref() => None,
            SaveTarget::Folder(id) => Some(Some(id.clone())),
        };
        let mut move_failed = destination.is_some()
            && (ids.len() != count
                || saved
                    .results
                    .iter()
                    .any(|item| item.outcome == MutationOutcome::Unknown));
        if let Some(destination) = destination
            && !ids.is_empty()
        {
            for (index, chunk) in ids.chunks(crate::limits::WRITE_BATCH_MAX).enumerate() {
                match self
                    .drive
                    .move_entries(
                        session,
                        &format!("share-place:{request}:{index}"),
                        chunk.to_vec(),
                        destination.clone(),
                    )
                    .await
                {
                    Ok(results)
                        if results.len() == chunk.len()
                            && results
                                .iter()
                                .all(|item| item.outcome == MutationOutcome::Succeeded)
                            && chunk.iter().all(|id| {
                                results.iter().filter(|item| &item.entry_id == id).count() == 1
                            }) => {}
                    _ => {
                        move_failed = true;
                        break;
                    }
                }
            }
        }
        let landed = if matches!(target, SaveTarget::Landing) || move_failed {
            Some(LandedFolder {
                id: landing,
                name: SAVED_SHARES_FOLDER.into(),
            })
        } else {
            Some(LandedFolder {
                id: match target {
                    SaveTarget::Folder(id) => Some(id.clone()),
                    _ => None,
                },
                name,
            })
        };
        Ok(SavedShare {
            results: saved.results,
            created_ids: ids,
            landed,
            move_failed,
            target_label: label,
        })
    }
}

fn created_ids(
    results: &[BatchItemResult],
    created: &[(String, EntryId)],
    before: Option<&[EntryId]>,
    observed: Option<&[DriveEntry]>,
) -> Vec<EntryId> {
    let mut ids = Vec::new();
    for item in results
        .iter()
        .filter(|item| item.outcome == MutationOutcome::Succeeded)
    {
        let item_plain = SharedRef::parse(&item.entry_id)
            .map(|reference| reference.file_id)
            .unwrap_or_else(|| item.entry_id.0.clone());
        let mapped: Vec<_> = created
            .iter()
            .filter(|(shared, _)| {
                let shared_plain = SharedRef::parse(&EntryId(shared.clone()))
                    .map(|reference| reference.file_id)
                    .unwrap_or_else(|| shared.clone());
                shared_plain == item_plain
            })
            .collect();
        let id = if mapped.len() == 1 {
            Some(mapped[0].1.clone())
        } else if mapped.is_empty() && !item.name.is_empty() {
            match (before, observed) {
                (Some(before), Some(observed))
                    if results
                        .iter()
                        .filter(|other| other.name == item.name)
                        .count()
                        == 1 =>
                {
                    let matches: Vec<_> = observed
                        .iter()
                        .filter(|entry| !before.contains(&entry.id) && entry.name == item.name)
                        .collect();
                    if matches.len() == 1 {
                        Some(matches[0].id.clone())
                    } else {
                        None
                    }
                }
                _ => None,
            }
        } else {
            None
        };
        if let Some(id) = id
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids
}

//! Saving external shares into the drive.

use mypikpak_domain::{
    drive::{EntryId, MutationOutcome},
    error::DomainError,
    share::{ResolveOutcome, SaveTarget, SharedRef},
};

use crate::share::SavedShare;

use crate::share::{
    state::{Digest, Observation, Settlement},
    views::{SHARE_RESOLVE_OPERATION, SHARE_SAVE_OPERATION},
};

use crate::share::service::{
    ShareService, batch_item, normalize_code, normalize_save_ids, sorted, validate_passcode,
    validate_text,
};

fn plain_id(id: &EntryId) -> String {
    SharedRef::parse(id)
        .map(|reference| reference.file_id)
        .unwrap_or_else(|| id.0.clone())
}

impl ShareService {
    #[allow(clippy::too_many_arguments)]
    pub async fn save(
        &self,
        session: &str,
        request: &str,
        code: &str,
        passcode: Option<&str>,
        ids: Vec<String>,
        item_names: Option<Vec<String>>,
        target: SaveTarget,
    ) -> Result<SavedShare, DomainError> {
        let remote = self.remote(SHARE_SAVE_OPERATION)?;
        let code = normalize_code(code)?;
        validate_passcode(passcode)?;
        let (ids, supplied_names) = normalize_save_ids(ids, item_names)?;
        if let SaveTarget::Folder(id) = &target {
            validate_text(&id.0)?;
        }
        let plain_ids: Vec<String> = ids
            .iter()
            .map(|id| plain_id(&EntryId(id.clone())))
            .collect();
        let digest = Digest::Save(
            sorted(&plain_ids),
            target.clone(),
            crate::shared::ids::stable_tag(b"share-save", &[&code, passcode.unwrap_or("")]),
        );
        let _write = self.write_gate.lock().await;
        let (epoch, account, previous) = self.replay(session, request, &digest)?;
        if let Some(Settlement::Saved(saved)) = previous {
            return Ok(saved);
        }

        let snapshot = if let Ok(resolver) = self.remote(SHARE_RESOLVE_OPERATION) {
            let resolved = resolver.resolve(&account, &code, passcode).await;
            self.scoped(session, Some(epoch), |_, _, _| match resolved? {
                ResolveOutcome::Ok(snapshot) => Ok(Some(snapshot)),
                ResolveOutcome::PasscodeRequired => Err(DomainError::PasscodeRequired),
                ResolveOutcome::Unavailable { .. } => Err(DomainError::ShareNotFound),
            })?
        } else {
            None
        };
        let mut items = Vec::with_capacity(ids.len());
        for (id, supplied_name) in ids.iter().zip(supplied_names.iter()) {
            let shared_ref = SharedRef::parse(&EntryId(id.clone()));
            let raw_id = shared_ref
                .as_ref()
                .map(|reference| reference.file_id.as_str())
                .unwrap_or(id.as_str());
            let name = match &snapshot {
                Some(snapshot) => match snapshot.items.iter().find(|item| {
                    let item_raw = SharedRef::parse(&EntryId(item.id.clone()))
                        .map(|reference| reference.file_id)
                        .unwrap_or_else(|| item.id.clone());
                    item_raw == raw_id
                }) {
                    Some(item) => item.name.clone(),
                    None if shared_ref.is_some() => supplied_name.clone().unwrap_or_default(),
                    None => return Err(DomainError::InvalidInput),
                },
                None => supplied_name.clone().unwrap_or_default(),
            };
            items.push(batch_item(
                EntryId(id.clone()),
                name,
                MutationOutcome::Unknown,
            ));
        }
        let (target_label, target_name) = if let SaveTarget::Folder(id) = &target {
            match self.drive.get_entry(session, id).await {
                Ok(detail) if detail.entry.kind == mypikpak_domain::drive::EntryKind::Folder => {
                    let name = detail.entry.name.clone();
                    let label = detail
                        .location_path
                        .into_iter()
                        .map(|ancestor| ancestor.name)
                        .chain([detail.entry.name])
                        .collect::<Vec<_>>()
                        .join(" / ");
                    (label, name)
                }
                Ok(_) => return Err(DomainError::InvalidInput),
                Err(DomainError::UnsupportedCapability) => {
                    ("所选文件夹".into(), "所选文件夹".into())
                }
                Err(error) => return Err(error),
            }
        } else if target == SaveTarget::Landing {
            let name = super::placement::SAVED_SHARES_FOLDER.into();
            (name, super::placement::SAVED_SHARES_FOLDER.into())
        } else {
            let name = "全部文件".into();
            (name, "全部文件".into())
        };
        // PV3-09 (PV-18): adapter results may arrive with blank names;
        // settle them against the names the resolve snapshot or caller captured above.
        let captured: Vec<(String, String)> = items
            .iter()
            .map(|item| (plain_id(&item.entry_id), item.name.clone()))
            .collect();
        let before = self
            .observe_landing(session, epoch)
            .await?
            .map(|entries| entries.into_iter().map(|entry| entry.id).collect());
        let receipt = self.reserve(
            session,
            epoch,
            request,
            digest,
            Observation::Save {
                before: before.clone(),
                items,
            },
        )?;
        let result = match remote.save(&account, &code, passcode, &ids).await {
            Ok(mut saved) => {
                for item in &mut saved.results {
                    if item.outcome == MutationOutcome::Unknown {
                        item.receipt = Some(receipt.clone());
                    }
                    let item_plain = plain_id(&item.entry_id);
                    if item.name.is_empty()
                        && let Some((_, name)) = captured
                            .iter()
                            .find(|(id, name)| *id == item_plain && !name.is_empty())
                    {
                        item.name = name.clone();
                    }
                }
                self.place_saved(
                    session,
                    epoch,
                    super::placement::Placement {
                        request,
                        target: &target,
                        label: target_label,
                        name: target_name,
                        before,
                    },
                    saved,
                )
                .await
                .map(Settlement::Saved)
            }
            Err(error) => Err(error),
        };
        match self.settle(session, epoch, request, result)? {
            Settlement::Saved(saved) => Ok(saved),
            _ => Err(DomainError::StorageFailed),
        }
    }
}

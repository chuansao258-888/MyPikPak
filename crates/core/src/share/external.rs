//! Saving external shares into the drive.

use mypikpak_domain::{
    drive::{EntryId, MutationOutcome},
    error::DomainError,
    share::ResolveOutcome,
};

use crate::share::SavedShare;

use crate::share::{
    state::{Digest, Observation, Settlement},
    views::{SHARE_RESOLVE_OPERATION, SHARE_SAVE_OPERATION},
};

use crate::share::service::{
    ShareService, batch_item, normalize_code, normalize_ids, sorted, validate_passcode,
    validate_text,
};

impl ShareService {
    pub async fn save(
        &self,
        session: &str,
        request: &str,
        code: &str,
        passcode: Option<&str>,
        ids: Vec<String>,
        target: Option<EntryId>,
    ) -> Result<SavedShare, DomainError> {
        let remote = self.remote(SHARE_SAVE_OPERATION)?;
        let code = normalize_code(code)?;
        validate_passcode(passcode)?;
        let ids = normalize_ids(ids)?;
        if let Some(id) = &target {
            validate_text(&id.0)?;
        }
        let digest = Digest::Save(
            sorted(&ids),
            target.clone(),
            crate::shared::ids::stable_tag(b"share-save", &[code, passcode.unwrap_or("")]),
        );
        let _write = self.write_gate.lock().await;
        let (epoch, account, previous) = self.replay(session, request, &digest)?;
        if let Some(Settlement::Saved(saved)) = previous {
            return Ok(saved);
        }

        let snapshot = if let Ok(resolver) = self.remote(SHARE_RESOLVE_OPERATION) {
            let resolved = resolver.resolve(&account, code, passcode).await;
            self.scoped(session, Some(epoch), |_, _, _| match resolved? {
                ResolveOutcome::Ok(snapshot) => Ok(Some(snapshot)),
                ResolveOutcome::PasscodeRequired => Err(DomainError::PasscodeRequired),
                ResolveOutcome::Unavailable { .. } => Err(DomainError::ShareNotFound),
            })?
        } else {
            None
        };
        let mut items = Vec::with_capacity(ids.len());
        for id in &ids {
            let name = match &snapshot {
                Some(snapshot) => snapshot
                    .items
                    .iter()
                    .find(|item| &item.id == id)
                    .ok_or(DomainError::InvalidInput)?
                    .name
                    .clone(),
                None => String::new(),
            };
            items.push(batch_item(
                EntryId(id.clone()),
                name,
                MutationOutcome::Unknown,
            ));
        }
        let target_label = if let Some(id) = &target {
            match self.drive.get_entry(session, id).await {
                Ok(detail) if detail.entry.kind == mypikpak_domain::drive::EntryKind::Folder => {
                    detail
                        .location_path
                        .into_iter()
                        .map(|ancestor| ancestor.name)
                        .chain([detail.entry.name])
                        .collect::<Vec<_>>()
                        .join(" / ")
                }
                Ok(_) => return Err(DomainError::InvalidInput),
                Err(DomainError::UnsupportedCapability) => "所选文件夹".into(),
                Err(error) => return Err(error),
            }
        } else {
            "我的云盘".into()
        };
        // PV3-09 (PV-18): adapter results may arrive with blank names;
        // settle them against the names the resolve snapshot captured above.
        let captured: Vec<(EntryId, String)> = items
            .iter()
            .map(|item| (item.entry_id.clone(), item.name.clone()))
            .collect();
        let before = self
            .observe_target(session, epoch, target.clone())
            .await?
            .map(|entries| entries.into_iter().map(|entry| entry.id).collect());
        let receipt = self.reserve(
            session,
            epoch,
            request,
            digest,
            Observation::Save {
                target: target.clone(),
                before,
                items,
            },
        )?;
        let result = remote
            .save(&account, code, passcode, &ids, target.as_ref())
            .await
            .map(|mut results| {
                for item in &mut results {
                    if item.outcome == MutationOutcome::Unknown {
                        item.receipt = Some(receipt.clone());
                    }
                    if item.name.is_empty()
                        && let Some((_, name)) = captured
                            .iter()
                            .find(|(entry_id, name)| *entry_id == item.entry_id && !name.is_empty())
                    {
                        item.name = name.clone();
                    }
                }
                Settlement::Saved(SavedShare {
                    results,
                    target_label,
                })
            });
        match self.settle(session, epoch, request, result)? {
            Settlement::Saved(saved) => Ok(saved),
            _ => unreachable!("save settles item results"),
        }
    }
}

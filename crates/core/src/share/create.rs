//! Share creation with pre-observation and replay-safe settlement.

use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    share::{CreatedShare, ShareExpiration},
};

use crate::share::{
    state::{Digest, Observation, Settlement},
    views::{SHARE_CREATE_OPERATION, SHARE_LIST_OPERATION},
};

use crate::share::service::{ShareService, normalize_ids, sorted, validate_expiration};

impl ShareService {
    pub async fn create(
        &self,
        session: &str,
        request: &str,
        ids: Vec<String>,
        expiration: ShareExpiration,
        password: bool,
    ) -> Result<CreatedShare, DomainError> {
        let remote = self.remote(SHARE_CREATE_OPERATION)?;
        let ids = normalize_ids(ids)?;
        validate_expiration(&expiration, self.clock.today_local())?;
        let digest = Digest::Create(sorted(&ids), expiration.clone(), password);
        let ids: Vec<_> = ids.into_iter().map(EntryId).collect();
        let _write = self.write_gate.lock().await;
        let (epoch, account, previous) = self.replay(session, request, &digest)?;
        if let Some(Settlement::Created(created)) = previous {
            return Ok(created);
        }

        let mut names = Vec::with_capacity(ids.len());
        for id in &ids {
            match self.drive.get_entry(session, id).await {
                Ok(detail) => names.push(detail.entry.name),
                Err(DomainError::UnsupportedCapability) => break,
                Err(error) => return Err(error),
            }
        }
        let name = (names.len() == ids.len()).then(|| {
            names.sort_unstable();
            names.join("、")
        });
        let before = if let Ok(list) = self.remote(SHARE_LIST_OPERATION) {
            self.observe_shares(session, epoch, &account, list)
                .await?
                .map(|items| items.into_iter().map(|record| record.id).collect())
        } else {
            None
        };
        let record_name = name.clone();
        self.reserve(
            session,
            epoch,
            request,
            digest,
            Observation::Share {
                id: None,
                name,
                expiration: expiration.display_label(),
                before,
            },
        )?;
        let result = remote
            .create(&account, &ids, &expiration, password)
            .await
            .map(|mut created| {
                // PV3-06: upstream create answers carry no name; fill a
                // blank record name from the pre-captured joined names.
                if created.record.name.is_empty()
                    && let Some(captured) = &record_name
                {
                    created.record.name = captured.clone();
                }
                Settlement::Created(created)
            });
        match self.settle(session, epoch, request, result)? {
            Settlement::Created(created) => {
                self.scoped(session, Some(epoch), |_, _, state| {
                    state.cache_detail(created.clone());
                    Ok(())
                })?;
                Ok(created)
            }
            _ => Err(DomainError::StorageFailed),
        }
    }
}

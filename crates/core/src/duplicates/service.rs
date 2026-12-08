use std::sync::Arc;

use mypikpak_domain::{
    drive::EntryId,
    duplicates::{DuplicateQuery, DuplicateResult},
    error::DomainError,
    session::AccountScope,
};

use crate::{drive::DriveRemote, duplicates::DuplicatesStore, session::SessionService};

const VERIFY_BATCH_SIZE: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateVerification {
    pub entry_id: EntryId,
    pub exists: bool,
    pub trashed: bool,
    pub content_hash: Option<String>,
    pub size_bytes: Option<u64>,
}

/// Session-fenced duplicate reads. Storage is synchronous over SQLite's WAL read pool;
/// detail verification deliberately calls the provider's online `get_entry` port.
pub struct DuplicatesService {
    session: Arc<SessionService>,
    store: Arc<dyn DuplicatesStore>,
    remote: Arc<dyn DriveRemote>,
}

impl DuplicatesService {
    pub fn new(
        session: Arc<SessionService>,
        store: Arc<dyn DuplicatesStore>,
        remote: Arc<dyn DriveRemote>,
    ) -> Self {
        Self {
            session,
            store,
            remote,
        }
    }

    pub fn find(
        &self,
        expected_session_id: &str,
        query: &DuplicateQuery,
    ) -> Result<DuplicateResult, DomainError> {
        let (epoch, account) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    Ok((epoch, account.clone()))
                })?;
        let result = self.store.duplicates(account.as_ref(), query)?;
        self.ensure_live(expected_session_id, epoch, &account)?;
        Ok(result)
    }

    pub async fn verify(
        &self,
        expected_session_id: &str,
        entry_ids: Vec<EntryId>,
    ) -> Result<Vec<DuplicateVerification>, DomainError> {
        let (epoch, account) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    Ok((epoch, account.clone()))
                })?;
        let mut results = Vec::with_capacity(entry_ids.len());
        for batch in entry_ids.chunks(VERIFY_BATCH_SIZE) {
            self.ensure_live(expected_session_id, epoch, &account)?;
            let mut join_set = tokio::task::JoinSet::new();
            for (index, id) in batch.iter().enumerate() {
                let remote = self.remote.clone();
                let account = account.clone();
                let id = id.clone();
                join_set.spawn(async move {
                    let outcome = match remote.get_entry(&account, &id).await {
                        Ok(detail) => Ok(DuplicateVerification {
                            entry_id: id,
                            exists: true,
                            trashed: false,
                            content_hash: detail.entry.content_hash,
                            size_bytes: detail.entry.size_bytes,
                        }),
                        Err(DomainError::DriveNotFound) => Ok(DuplicateVerification {
                            entry_id: id,
                            exists: false,
                            trashed: true,
                            content_hash: None,
                            size_bytes: None,
                        }),
                        Err(error) => Err(error),
                    };
                    (index, outcome)
                });
            }
            let mut ordered: Vec<Option<DuplicateVerification>> = vec![None; batch.len()];
            while let Some(joined) = join_set.join_next().await {
                let (index, outcome) = joined.map_err(|_| DomainError::OutcomeUnknown)?;
                match outcome {
                    Ok(item) => ordered[index] = Some(item),
                    Err(error) => {
                        join_set.abort_all();
                        return Err(error);
                    }
                }
            }
            self.ensure_live(expected_session_id, epoch, &account)?;
            results.extend(ordered.into_iter().flatten());
        }
        self.ensure_live(expected_session_id, epoch, &account)?;
        Ok(results)
    }

    fn ensure_live(
        &self,
        expected_session_id: &str,
        epoch: u64,
        account: &AccountScope,
    ) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, live| {
                (live == account)
                    .then_some(())
                    .ok_or(DomainError::SessionChanged)
            })
    }
}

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
    /// CTL-7: the provider could not confirm this entry (non-"not found" error);
    /// cleanup skips it and never deletes an unconfirmed file.
    pub unverified: bool,
    pub content_hash: Option<String>,
    pub size_bytes: Option<u64>,
}

/// CTL-7: one entry's lookup result, never an abort signal. `None` is the
/// provider's "not found" answer; an error marks the entry unverified while the
/// rest of the batch keeps verifying.
fn verification_from_lookup(
    id: EntryId,
    lookup: Result<Option<(Option<String>, Option<u64>)>, DomainError>,
) -> DuplicateVerification {
    match lookup {
        Ok(Some((content_hash, size_bytes))) => DuplicateVerification {
            entry_id: id,
            exists: true,
            trashed: false,
            unverified: false,
            content_hash,
            size_bytes,
        },
        Ok(None) => DuplicateVerification {
            entry_id: id,
            exists: false,
            trashed: true,
            unverified: false,
            content_hash: None,
            size_bytes: None,
        },
        Err(_) => DuplicateVerification {
            entry_id: id,
            exists: false,
            trashed: false,
            unverified: true,
            content_hash: None,
            size_bytes: None,
        },
    }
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
                    let lookup = match remote.get_entry(&account, &id).await {
                        Ok(detail) => Ok(Some((detail.entry.content_hash, detail.entry.size_bytes))),
                        Err(DomainError::DriveNotFound) => Ok(None),
                        Err(error) => Err(error),
                    };
                    (index, verification_from_lookup(id, lookup))
                });
            }
            let mut ordered: Vec<Option<DuplicateVerification>> = vec![None; batch.len()];
            while let Some(joined) = join_set.join_next().await {
                let (index, verification) = joined.map_err(|_| DomainError::OutcomeUnknown)?;
                ordered[index] = Some(verification);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dup_verify_single_failure_marks_unverified_not_abort() {
        let results = vec![
            verification_from_lookup(
                EntryId("ok".into()),
                Ok(Some((Some("hash".into()), Some(42)))),
            ),
            verification_from_lookup(EntryId("flaky".into()), Err(DomainError::NetworkFailed)),
            verification_from_lookup(EntryId("gone".into()), Ok(None)),
        ];
        assert_eq!(
            results.len(),
            3,
            "one failed lookup must not drop the rest of the batch"
        );
        assert!(results[0].exists && !results[0].unverified);
        assert!(
            results[1].unverified && !results[1].exists,
            "a provider error marks the entry unverified"
        );
        assert_eq!(results[1].content_hash, None);
        assert_eq!(results[1].size_bytes, None);
        assert!(
            !results[2].unverified && results[2].trashed,
            "the provider's not-found answer stays a confirmed miss, not unverified"
        );
        assert_eq!(results[2].entry_id, EntryId("gone".into()));
    }
}

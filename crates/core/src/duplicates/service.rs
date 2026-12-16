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

/// Provider lookup: `Some((content_hash, size_bytes))` or `None` when missing.
type EntryLookup = Result<Option<(Option<String>, Option<u64>)>, DomainError>;

/// CTL-7: one entry's lookup result, never an abort signal. `None` is the
/// provider's "not found" answer; an error marks the entry unverified while the
/// rest of the batch keeps verifying.
// reuse-ignore: Rust provider-lookup mapper; the flagged overlap is the UI TypeScript DTO type (cross-language false positive, gate follow-up G11-XL)
fn verification_from_lookup(id: EntryId, lookup: EntryLookup) -> DuplicateVerification {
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
                crate::shared::tasks::join_spawn(&mut join_set, async move {
                    let lookup = match remote.get_entry(&account, &id).await {
                        Ok(detail) => {
                            Ok(Some((detail.entry.content_hash, detail.entry.size_bytes)))
                        }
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
    use std::{collections::HashMap, sync::Arc, time::Duration};

    use mypikpak_domain::{
        drive::{DriveEntry, DriveEntryDetail, EntryCategory, EntryKind},
        session::AttemptId,
    };

    use crate::{
        capability::{AdapterKind, CapabilityService},
        drive::DriveFuture,
        session::{
            AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, PortResult,
            SessionService, StoredCredential,
        },
    };

    use super::*;

    #[derive(Default)]
    struct TestIdentity;

    fn test_credential() -> StoredCredential {
        StoredCredential {
            account_scope: "synthetic-account".into(),
            account_label: "Synthetic".into(),
            access_token: "synthetic-access".into(),
            refresh_token: "synthetic-refresh".into(),
        }
    }

    impl AuthRemote for TestIdentity {
        fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
            Box::pin(async {
                Ok(AuthLaunchTicket {
                    browser_return: Box::pin(async {}),
                })
            })
        }

        fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, StoredCredential> {
            Box::pin(async { Ok(test_credential()) })
        }

        fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
            Box::pin(async { Ok(()) })
        }

        fn refresh_tokens<'a>(
            &'a self,
            _: &'a AccountScope,
            _: &'a str,
        ) -> PortResult<'a, StoredCredential> {
            Box::pin(async { Ok(test_credential()) })
        }

        fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
            Box::pin(async { Ok(()) })
        }
    }

    impl CredentialStore for TestIdentity {
        fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
            Box::pin(async { Ok(None) })
        }

        fn save<'a>(&'a self, _: &'a StoredCredential) -> PortResult<'a, ()> {
            Box::pin(async { Ok(()) })
        }

        fn clear(&self) -> PortResult<'_, ()> {
            Box::pin(async { Ok(()) })
        }

        fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
            Box::pin(async { Ok(None) })
        }

        fn write_revocation<'a>(&'a self, _: &'a AccountScope) -> PortResult<'a, ()> {
            Box::pin(async { Ok(()) })
        }

        fn remove_revocation(&self) -> PortResult<'_, ()> {
            Box::pin(async { Ok(()) })
        }
    }

    struct EmptyDuplicatesStore;

    impl DuplicatesStore for EmptyDuplicatesStore {
        fn duplicates(&self, _: &str, _: &DuplicateQuery) -> Result<DuplicateResult, DomainError> {
            Ok(DuplicateResult {
                generation: None,
                coverage: Default::default(),
                groups: Vec::new(),
            })
        }
    }

    struct EntryLookupRemote {
        failing: String,
        entries: HashMap<String, (Option<String>, Option<u64>)>,
    }

    impl DriveRemote for EntryLookupRemote {
        fn list_directory<'a>(
            &'a self,
            _: &'a AccountScope,
            _: &'a mypikpak_domain::drive::DriveListQuery,
        ) -> DriveFuture<'a, mypikpak_domain::drive::DrivePage> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }

        fn get_entry<'a>(
            &'a self,
            _: &'a AccountScope,
            id: &'a EntryId,
        ) -> DriveFuture<'a, DriveEntryDetail> {
            let entry_id = id.0.clone();
            let failing = self.failing.clone();
            let known = self.entries.get(&entry_id).cloned();
            Box::pin(async move {
                if entry_id == failing {
                    return Err(DomainError::NetworkFailed);
                }
                let (content_hash, size_bytes) = known.ok_or(DomainError::DriveNotFound)?;
                Ok(DriveEntryDetail {
                    entry: DriveEntry {
                        width: None,
                        height: None,
                        id: EntryId(entry_id.clone()),
                        name: entry_id,
                        kind: EntryKind::File,
                        category: EntryCategory::Other,
                        size_bytes,
                        content_hash,
                        modified_at: None,
                        created_at: None,
                        starred: false,
                    },
                    location_path: Vec::new(),
                    created_at: None,
                    folder_stats: None,
                    add_source: None,
                    source_link: None,
                })
            })
        }
    }

    #[test]
    fn dup_verify_single_failure_marks_unverified_not_abort() {
        let results = [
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

    #[tokio::test]
    async fn dup_verify_service_provider_error_does_not_abort_batch() {
        let identity = Arc::new(TestIdentity);
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
                &[(LOGIN_OPERATION, AdapterKind::Fake)],
            )
            .unwrap(),
        );
        let session = Arc::new(SessionService::new(
            "dup-verify-test".into(),
            capability,
            Some(identity.clone() as Arc<dyn AuthRemote>),
            identity as Arc<dyn CredentialStore>,
        ));
        let started = tokio::time::timeout(Duration::from_secs(5), session.start_login())
            .await
            .expect("start_login did not time out")
            .expect("login starts");
        tokio::time::timeout(
            Duration::from_secs(5),
            session.run_login(&started.attempt_id),
        )
        .await
        .expect("run_login did not time out");
        let projection =
            tokio::time::timeout(Duration::from_secs(5), session.restore_or_get_session())
                .await
                .expect("restore_or_get_session did not time out")
                .expect("session projection");
        let session_id = projection
            .session
            .expect("authenticated session")
            .session_id;

        let ids = vec![
            EntryId("ok-0".into()),
            EntryId("ok-1".into()),
            EntryId("ok-2".into()),
            EntryId("flaky".into()),
            EntryId("ok-4".into()),
            EntryId("ok-5".into()),
            EntryId("ok-6".into()),
            EntryId("ok-7".into()),
            EntryId("ok-8".into()),
            EntryId("ok-9".into()),
        ];
        let entries = ids
            .iter()
            .filter(|id| id.0 != "flaky")
            .map(|id| (id.0.clone(), (Some("hash".into()), Some(42))))
            .collect();
        let service = DuplicatesService::new(
            session,
            Arc::new(EmptyDuplicatesStore),
            Arc::new(EntryLookupRemote {
                failing: "flaky".into(),
                entries,
            }),
        );

        let results = tokio::time::timeout(
            Duration::from_secs(5),
            service.verify(&session_id, ids.clone()),
        )
        .await
        .expect("verify did not time out")
        .expect("one provider error must not abort the batch");

        assert_eq!(results.len(), ids.len());
        for (result, id) in results.iter().zip(ids.iter()) {
            assert_eq!(result.entry_id, *id);
            if id.0 == "flaky" {
                assert!(
                    result.unverified,
                    "provider error marks only that entry unverified"
                );
                assert!(!result.exists);
                assert_eq!(result.content_hash, None);
                assert_eq!(result.size_bytes, None);
            } else {
                assert!(!result.unverified);
                assert!(result.exists);
                assert_eq!(result.content_hash.as_deref(), Some("hash"));
                assert_eq!(result.size_bytes, Some(42));
            }
        }
        assert_eq!(results.iter().filter(|result| result.unverified).count(), 1);
    }
}

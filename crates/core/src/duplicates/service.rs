use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    drive::EntryId,
    duplicates::{DuplicateQuery, DuplicateResult, KeepRule},
    error::DomainError,
    session::AccountScope,
};

use crate::{
    drive::DriveRemote,
    duplicates::{CancelFlag, DuplicatesStore, validate_keep_rules},
    session::SessionService,
};

use crate::limits::{DUPLICATE_PENDING_CANCELS_MAX, VERIFY_BATCH_SIZE};

struct ActiveSearch {
    search_id: String,
    flag: CancelFlag,
    token: u64,
}

#[derive(Default)]
struct RunningSearches {
    next_token: u64,
    by_session: HashMap<String, ActiveSearch>,
    /// B10: CLI duplicate searches live in their own slot so they never cancel the page.
    cli_by_session: HashMap<String, ActiveSearch>,
    pending_cancels: VecDeque<(String, String)>,
}

impl RunningSearches {
    fn slot_mut(&mut self, is_cli: bool) -> &mut HashMap<String, ActiveSearch> {
        if is_cli {
            &mut self.cli_by_session
        } else {
            &mut self.by_session
        }
    }

    fn take_pending_cancel(&mut self, session_id: &str, search_id: &str) -> bool {
        if let Some(index) = self
            .pending_cancels
            .iter()
            .position(|(session, id)| session == session_id && id == search_id)
        {
            self.pending_cancels.remove(index);
            return true;
        }
        false
    }

    fn record_pending_cancel(&mut self, session_id: &str, search_id: &str) {
        if self
            .pending_cancels
            .iter()
            .any(|(session, id)| session == session_id && id == search_id)
        {
            return;
        }
        if self.pending_cancels.len() >= DUPLICATE_PENDING_CANCELS_MAX {
            self.pending_cancels.pop_front();
        }
        self.pending_cancels
            .push_back((session_id.to_owned(), search_id.to_owned()));
    }
}

struct ActiveSearchGuard<'a> {
    running: &'a Mutex<RunningSearches>,
    session_id: String,
    token: u64,
    is_cli: bool,
}

impl Drop for ActiveSearchGuard<'_> {
    fn drop(&mut self) {
        let mut state = self
            .running
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let slot = state.slot_mut(self.is_cli);
        if slot
            .get(&self.session_id)
            .is_some_and(|active| active.token == self.token)
        {
            slot.remove(&self.session_id);
        }
    }
}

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
    running: Mutex<RunningSearches>,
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
            running: Mutex::new(RunningSearches::default()),
        }
    }

    pub fn find(
        &self,
        expected_session_id: &str,
        search_id: &str,
        query: &DuplicateQuery,
    ) -> Result<DuplicateResult, DomainError> {
        self.find_in_slot(expected_session_id, search_id, query, false)
    }

    /// B10: runs a CLI duplicate search in its own slot beside the page's slot.
    pub fn find_cli(
        &self,
        expected_session_id: &str,
        search_id: &str,
        query: &DuplicateQuery,
    ) -> Result<DuplicateResult, DomainError> {
        self.find_in_slot(expected_session_id, search_id, query, true)
    }

    fn find_in_slot(
        &self,
        expected_session_id: &str,
        search_id: &str,
        query: &DuplicateQuery,
        is_cli: bool,
    ) -> Result<DuplicateResult, DomainError> {
        let (epoch, account) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    Ok((epoch, account.clone()))
                })?;
        let (flag, token, replaced) = {
            let mut state = self
                .running
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if !is_cli
                && !search_id.is_empty()
                && state.take_pending_cancel(expected_session_id, search_id)
            {
                return Err(DomainError::Cancelled);
            }
            state.next_token += 1;
            let token = state.next_token;
            let flag = CancelFlag::new();
            let replaced = state.slot_mut(is_cli).insert(
                expected_session_id.to_owned(),
                ActiveSearch {
                    search_id: search_id.to_owned(),
                    flag: flag.clone(),
                    token,
                },
            );
            (flag, token, replaced)
        };
        if let Some(previous) = replaced {
            previous.flag.cancel();
        }
        let _guard = ActiveSearchGuard {
            running: &self.running,
            session_id: expected_session_id.to_owned(),
            token,
            is_cli,
        };
        let result = self.store.duplicates(account.as_ref(), query, &flag)?;
        if flag.is_cancelled() {
            return Err(DomainError::Cancelled);
        }
        self.ensure_live(expected_session_id, epoch, &account)?;
        Ok(result)
    }

    pub fn cancel(&self, expected_session_id: &str, search_id: &str) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, _| Ok(()))?;
        if search_id.is_empty() {
            return Ok(());
        }
        let to_cancel = {
            let mut state = self
                .running
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(active) = state.by_session.get(expected_session_id)
                && active.search_id == search_id
            {
                Some(active.flag.clone())
            } else {
                // Keep the id briefly in case the cancel arrived before `find` registered.
                state.record_pending_cancel(expected_session_id, search_id);
                None
            }
        };
        if let Some(flag) = to_cancel {
            flag.cancel();
        }
        Ok(())
    }

    pub fn keep_rules(&self, expected_session_id: &str) -> Result<Vec<KeepRule>, DomainError> {
        let (epoch, account) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    Ok((epoch, account.clone()))
                })?;
        let rules = self.store.keep_rules(account.as_ref())?;
        self.ensure_live(expected_session_id, epoch, &account)?;
        Ok(rules)
    }

    pub async fn set_keep_rules(
        &self,
        expected_session_id: &str,
        rules: Vec<KeepRule>,
    ) -> Result<Vec<KeepRule>, DomainError> {
        validate_keep_rules(&rules)?;
        let store = self.store.clone();
        self.session
            .with_committed_write(expected_session_id, None, move |account| {
                store.set_keep_rules(account.as_ref(), &rules)?;
                Ok(rules)
            })
            .await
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
    use std::{
        collections::HashMap,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };

    use mypikpak_domain::{
        drive::{DriveEntry, DriveEntryDetail, EntryCategory, EntryKind},
        duplicates::{KeepRule, KeepRuleKind},
    };

    use crate::{
        capability::{AdapterKind, CapabilityService},
        drive::DriveFuture,
        session::{
            AuthRemote, LOGIN_OPERATION, SessionService,
            test_support::{StubAuth as TestIdentity, StubCredentialStore},
        },
    };

    use super::*;

    struct EmptyDuplicatesStore;

    impl crate::duplicates::DuplicateRulesStore for EmptyDuplicatesStore {
        fn keep_rules(&self, _: &str) -> Result<Vec<KeepRule>, DomainError> {
            Ok(mypikpak_domain::duplicates::default_keep_rules())
        }

        fn set_keep_rules(&self, _: &str, _: &[KeepRule]) -> Result<(), DomainError> {
            Ok(())
        }
    }

    impl DuplicatesStore for EmptyDuplicatesStore {
        fn duplicates(
            &self,
            _: &str,
            _: &DuplicateQuery,
            _: &CancelFlag,
        ) -> Result<DuplicateResult, DomainError> {
            Ok(DuplicateResult {
                generation: None,
                coverage: Default::default(),
                groups: Vec::new(),
                folders: Vec::new(),
            })
        }
    }

    #[derive(Default)]
    struct RecordingRulesStore {
        rules: Mutex<Vec<KeepRule>>,
        reads: AtomicUsize,
        writes: AtomicUsize,
        last_account: Mutex<Option<String>>,
    }

    impl crate::duplicates::DuplicateRulesStore for RecordingRulesStore {
        fn keep_rules(&self, account: &str) -> Result<Vec<KeepRule>, DomainError> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            *self.last_account.lock().unwrap() = Some(account.to_owned());
            Ok(self.rules.lock().unwrap().clone())
        }

        fn set_keep_rules(&self, account: &str, rules: &[KeepRule]) -> Result<(), DomainError> {
            self.writes.fetch_add(1, Ordering::SeqCst);
            *self.last_account.lock().unwrap() = Some(account.to_owned());
            *self.rules.lock().unwrap() = rules.to_vec();
            Ok(())
        }
    }

    impl DuplicatesStore for RecordingRulesStore {
        fn duplicates(
            &self,
            _: &str,
            _: &DuplicateQuery,
            _: &CancelFlag,
        ) -> Result<DuplicateResult, DomainError> {
            Ok(DuplicateResult {
                generation: None,
                coverage: Default::default(),
                groups: Vec::new(),
                folders: Vec::new(),
            })
        }
    }

    struct BlockingDuplicatesStore {
        started: std::sync::mpsc::Sender<CancelFlag>,
        release: Mutex<std::sync::mpsc::Receiver<()>>,
        calls: AtomicUsize,
    }

    impl crate::duplicates::DuplicateRulesStore for BlockingDuplicatesStore {
        fn keep_rules(&self, _: &str) -> Result<Vec<KeepRule>, DomainError> {
            Ok(mypikpak_domain::duplicates::default_keep_rules())
        }

        fn set_keep_rules(&self, _: &str, _: &[KeepRule]) -> Result<(), DomainError> {
            Ok(())
        }
    }

    impl DuplicatesStore for BlockingDuplicatesStore {
        fn duplicates(
            &self,
            _: &str,
            _: &DuplicateQuery,
            cancel: &CancelFlag,
        ) -> Result<DuplicateResult, DomainError> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            if call == 0 {
                let _ = self.started.send(cancel.clone());
                let _ = self
                    .release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5));
            }
            if cancel.is_cancelled() {
                return Err(DomainError::Cancelled);
            }
            Ok(DuplicateResult {
                generation: None,
                coverage: Default::default(),
                groups: Vec::new(),
                folders: Vec::new(),
            })
        }
    }

    fn all_query() -> DuplicateQuery {
        DuplicateQuery {
            scope: mypikpak_domain::duplicates::DuplicateScope::All,
            categories: Vec::new(),
            min_size_bytes: 0,
        }
    }

    #[tokio::test]
    async fn lc123_newer_search_ends_the_older_one() {
        let (session, session_id, _) = authenticated_session().await;
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let store = Arc::new(BlockingDuplicatesStore {
            started: started_tx,
            release: Mutex::new(release_rx),
            calls: AtomicUsize::new(0),
        });
        let service = Arc::new(DuplicatesService::new(
            session,
            store,
            Arc::new(EntryLookupRemote {
                failing: String::new(),
                entries: HashMap::new(),
            }),
        ));
        let first_service = service.clone();
        let first_session = session_id.clone();
        let first =
            std::thread::spawn(move || first_service.find(&first_session, "s-1", &all_query()));
        let first_flag = started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!first_flag.is_cancelled());

        let second = service.find(&session_id, "s-2", &all_query());
        assert!(second.is_ok());
        assert!(first_flag.is_cancelled());

        let _ = release_tx.send(());
        assert_eq!(first.join().unwrap(), Err(DomainError::Cancelled));
    }

    #[tokio::test]
    async fn lc123_cancel_with_foreign_or_old_id_does_nothing() {
        let (session, session_id, _) = authenticated_session().await;
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let store = Arc::new(BlockingDuplicatesStore {
            started: started_tx,
            release: Mutex::new(release_rx),
            calls: AtomicUsize::new(0),
        });
        let service = Arc::new(DuplicatesService::new(
            session,
            store,
            Arc::new(EntryLookupRemote {
                failing: String::new(),
                entries: HashMap::new(),
            }),
        ));
        let first_service = service.clone();
        let first_session = session_id.clone();
        let first =
            std::thread::spawn(move || first_service.find(&first_session, "s-live", &all_query()));
        let live_flag = started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        service.cancel(&session_id, "s-foreign").unwrap();
        service.cancel(&session_id, "s-old").unwrap();
        assert!(!live_flag.is_cancelled());

        let _ = release_tx.send(());
        assert!(first.join().unwrap().is_ok());
    }

    #[tokio::test]
    async fn lc123_cancel_stops_running_search() {
        let (session, session_id, _) = authenticated_session().await;
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let store = Arc::new(BlockingDuplicatesStore {
            started: started_tx,
            release: Mutex::new(release_rx),
            calls: AtomicUsize::new(0),
        });
        let service = Arc::new(DuplicatesService::new(
            session,
            store,
            Arc::new(EntryLookupRemote {
                failing: String::new(),
                entries: HashMap::new(),
            }),
        ));
        let first_service = service.clone();
        let first_session = session_id.clone();
        let first =
            std::thread::spawn(move || first_service.find(&first_session, "s-stop", &all_query()));
        let flag = started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        service.cancel(&session_id, "s-stop").unwrap();
        assert!(flag.is_cancelled());

        let _ = release_tx.send(());
        assert_eq!(first.join().unwrap(), Err(DomainError::Cancelled));
    }

    #[tokio::test]
    async fn lc123_cancel_before_start_ends_the_search() {
        let (session, session_id, _) = authenticated_session().await;
        let (started_tx, _started_rx) = std::sync::mpsc::channel();
        let (_release_tx, release_rx) = std::sync::mpsc::channel();
        let store = Arc::new(BlockingDuplicatesStore {
            started: started_tx,
            release: Mutex::new(release_rx),
            calls: AtomicUsize::new(0),
        });
        let service = DuplicatesService::new(
            session,
            store.clone(),
            Arc::new(EntryLookupRemote {
                failing: String::new(),
                entries: HashMap::new(),
            }),
        );
        service.cancel(&session_id, "s-early").unwrap();
        assert_eq!(
            service.find(&session_id, "s-early", &all_query()),
            Err(DomainError::Cancelled)
        );
        assert_eq!(store.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn lc123_cancel_fences_session() {
        let (session, session_id, _) = authenticated_session().await;
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let store = Arc::new(BlockingDuplicatesStore {
            started: started_tx,
            release: Mutex::new(release_rx),
            calls: AtomicUsize::new(0),
        });
        let service = Arc::new(DuplicatesService::new(
            session,
            store,
            Arc::new(EntryLookupRemote {
                failing: String::new(),
                entries: HashMap::new(),
            }),
        ));
        let first_service = service.clone();
        let first_session = session_id.clone();
        let first =
            std::thread::spawn(move || first_service.find(&first_session, "s-1", &all_query()));
        let flag = started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        assert_eq!(
            service.cancel("stale", "s-1"),
            Err(DomainError::SessionChanged)
        );
        assert!(!flag.is_cancelled());

        let _ = release_tx.send(());
        assert!(first.join().unwrap().is_ok());
    }

    struct EntryLookupRemote {
        failing: String,
        entries: HashMap<String, (Option<String>, Option<u64>)>,
    }

    async fn authenticated_session() -> (Arc<SessionService>, String, Arc<TestIdentity>) {
        let identity = Arc::new(TestIdentity::synthetic());
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
                &[(LOGIN_OPERATION, AdapterKind::Fake)],
            )
            .unwrap(),
        );
        let session = Arc::new(SessionService::new(
            "duplicates-rules-test".into(),
            capability,
            Some(identity.clone() as Arc<dyn AuthRemote>),
            Arc::new(StubCredentialStore::default()),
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
        (session, session_id, identity)
    }

    #[test]
    fn lc110_rules_are_checked() {
        assert!(serde_json::from_str::<KeepRule>(r#"{"kind":"unknown","folder":null}"#).is_err());
        assert_eq!(
            validate_keep_rules(&vec![
                KeepRule::plain(KeepRuleKind::DeleteRoot);
                crate::limits::DUPLICATE_KEEP_RULES_MAX + 1
            ]),
            Err(DomainError::InvalidInput)
        );
        assert_eq!(
            validate_keep_rules(&[KeepRule::in_folder(KeepRuleKind::KeepFolder, "", "电影")]),
            Err(DomainError::InvalidInput)
        );
        assert_eq!(
            validate_keep_rules(&[KeepRule::in_folder(KeepRuleKind::KeepFolder, "folder", " ")]),
            Err(DomainError::InvalidInput)
        );
        assert_eq!(
            validate_keep_rules(&[
                KeepRule::plain(KeepRuleKind::DeleteRoot),
                KeepRule::plain(KeepRuleKind::DeleteRoot),
            ]),
            Err(DomainError::InvalidInput)
        );
        assert_eq!(
            validate_keep_rules(&[
                KeepRule::in_folder(KeepRuleKind::KeepFolder, "folder", "电影"),
                KeepRule::in_folder(KeepRuleKind::KeepFolder, "folder", "电影"),
            ]),
            Err(DomainError::InvalidInput)
        );
        assert!(validate_keep_rules(&[]).is_ok());
    }

    #[tokio::test]
    async fn lc110_the_session_is_fenced() {
        let (session, session_id, _) = authenticated_session().await;
        let store = Arc::new(RecordingRulesStore {
            rules: Mutex::new(mypikpak_domain::duplicates::default_keep_rules()),
            ..Default::default()
        });
        let service = DuplicatesService::new(
            session,
            store.clone(),
            Arc::new(EntryLookupRemote {
                failing: String::new(),
                entries: HashMap::new(),
            }),
        );
        assert_eq!(
            service.keep_rules("stale"),
            Err(DomainError::SessionChanged)
        );
        assert_eq!(store.reads.load(Ordering::SeqCst), 0);

        let loaded = service.keep_rules(&session_id).unwrap();
        assert_eq!(loaded, mypikpak_domain::duplicates::default_keep_rules());
        let next = vec![KeepRule::plain(KeepRuleKind::DeleteCopyName)];
        assert_eq!(
            service
                .set_keep_rules(&session_id, next.clone())
                .await
                .unwrap(),
            next
        );
        assert_eq!(store.writes.load(Ordering::SeqCst), 1);
        assert_eq!(service.keep_rules(&session_id).unwrap(), next);
        assert_eq!(
            service.set_keep_rules("stale", Vec::new()).await,
            Err(DomainError::SessionChanged)
        );
        assert_eq!(store.writes.load(Ordering::SeqCst), 1);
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
        let identity = Arc::new(TestIdentity::synthetic());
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
            Arc::new(StubCredentialStore::default()),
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

    #[tokio::test]
    async fn cli_r18_duplicates_leaves_the_search_of_the_page() {
        let (session, session_id, _) = authenticated_session().await;
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let store = Arc::new(BlockingDuplicatesStore {
            started: started_tx,
            release: Mutex::new(release_rx),
            calls: AtomicUsize::new(0),
        });
        let service = Arc::new(DuplicatesService::new(
            session,
            store,
            Arc::new(EntryLookupRemote {
                failing: String::new(),
                entries: HashMap::new(),
            }),
        ));

        let page_service = service.clone();
        let page_session = session_id.clone();
        let page_thread =
            std::thread::spawn(move || page_service.find(&page_session, "page-1", &all_query()));
        let page_flag = started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let cli_service = service.clone();
        let cli_session = session_id.clone();
        let cli_result = cli_service.find_cli(&cli_session, "cli-1", &all_query());
        assert!(cli_result.is_ok());

        assert!(
            !page_flag.is_cancelled(),
            "CLI search must not cancel page search"
        );

        let _ = release_tx.send(());
        assert!(page_thread.join().unwrap().is_ok());
    }
}

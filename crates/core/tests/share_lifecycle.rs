use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{
        DriveFuture, DriveRemote, DriveService, GET_OPERATION, LIST_OPERATION, ReconcileOutcome,
    },
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, LogoutInput, PortResult,
        SessionService, StoredCredential,
    },
    share::{SHARE_OPERATIONS, ShareFuture, ShareRemote, ShareService},
};
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, DriveEntryDetail, DriveListQuery, DrivePage, EntryCategory,
        EntryId, EntryKind, MutationOutcome, MutationReceiptId,
    },
    error::DomainError::*,
    session::{AccountScope, AttemptId},
    share::{
        CreatedShare, ExternalShareSnapshot, ResolveOutcome, ShareDetail, ShareExpiration, ShareId,
        ShareListPage, ShareListQuery, ShareRecord, ShareSort, ShareStatus, ShareStatusFilter,
        SharedFileItem,
    },
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
};

#[derive(Default)]
struct Identity {
    account: Mutex<String>,
}

impl Identity {
    fn credentials(&self) -> StoredCredential {
        let account = self.account.lock().unwrap().clone();
        StoredCredential {
            account_scope: account.clone(),
            account_label: account,
            access_token: "fake".into(),
            refresh_token: "fake".into(),
        }
    }
}

impl AuthRemote for Identity {
    fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        Box::pin(async {
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async {}),
            })
        })
    }
    fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credentials()) })
    }
    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn refresh_tokens<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credentials()) })
    }
    fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

impl CredentialStore for Identity {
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

fn record(id: &str, expiration: &ShareExpiration) -> ShareRecord {
    ShareRecord {
        id: ShareId(id.into()),
        name: "照片".into(),
        status: ShareStatus::Active,
        expiration_display_label: Some(expiration.display_label()),
        created_at: None,
        modified_at: None,
        size_bytes: None,
        view_count: None,
        save_count: None,
        follower_count: None,
        file_count: None,
    }
}

fn drive_item(id: &str, name: &str) -> DriveEntry {
    DriveEntry {
        id: EntryId(id.into()),
        name: name.into(),
        kind: EntryKind::File,
        category: EntryCategory::Other,
        size_bytes: None,
        modified_at: None,
        starred: false,
    }
}

#[derive(Default)]
struct Probe {
    writes: AtomicUsize,
    lists: AtomicUsize,
    unknown: AtomicBool,
    ambiguous: AtomicBool,
    repeat_cursor: AtomicBool,
    late: AtomicBool,
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
    shares: Mutex<Vec<ShareDetail>>,
    saved: Mutex<Vec<DriveEntry>>,
}

impl DriveRemote for Probe {
    fn list_directory<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async {
            Ok(DrivePage {
                items: self.saved.lock().unwrap().clone(),
                next_cursor: None,
            })
        })
    }
    fn get_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async {
            Ok(DriveEntryDetail {
                entry: drive_item(&id.0, "照片"),
                location_path: vec![],
                created_at: None,
                folder_stats: None,
            })
        })
    }
}

impl ShareRemote for Probe {
    fn create<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a [EntryId],
        expiration: &'a ShareExpiration,
        password: bool,
    ) -> ShareFuture<'a, CreatedShare> {
        Box::pin(async move {
            let number = self.writes.fetch_add(1, SeqCst);
            let detail = CreatedShare {
                record: record(&format!("share-{number}"), expiration),
                share_url: "https://example.invalid/DEMO-test".into(),
                passcode: password.then(|| "TEST-code".into()),
            };
            {
                let mut list = self.shares.lock().unwrap();
                list.push(detail.clone());
                if self.ambiguous.load(SeqCst) {
                    let mut other = detail.clone();
                    other.record.id = ShareId("another".into());
                    list.push(other);
                }
            }
            if self.late.load(SeqCst) {
                self.entered.notify_one();
                self.release.notified().await;
            }
            if self.unknown.load(SeqCst) {
                Err(MutationUnknown)
            } else {
                Ok(detail)
            }
        })
    }
    fn list<'a>(
        &'a self,
        _: &'a AccountScope,
        query: &'a ShareListQuery,
    ) -> ShareFuture<'a, ShareListPage> {
        Box::pin(async move {
            self.lists.fetch_add(1, SeqCst);
            Ok(ShareListPage {
                items: self
                    .shares
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|item| item.record.clone())
                    .collect(),
                next_cursor: (self.repeat_cursor.load(SeqCst)
                    || query.filter == ShareStatusFilter::Active)
                    .then(|| "upstream-fixture".into()),
                counts: None,
            })
        })
    }
    fn get<'a>(&'a self, _: &'a AccountScope, id: &'a ShareId) -> ShareFuture<'a, ShareDetail> {
        Box::pin(async move {
            self.shares
                .lock()
                .unwrap()
                .iter()
                .find(|item| item.record.id == *id)
                .cloned()
                .ok_or(ShareNotFound)
        })
    }
    fn update<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a ShareId,
        expiration: &'a ShareExpiration,
    ) -> ShareFuture<'a, ShareDetail> {
        Box::pin(async move {
            self.writes.fetch_add(1, SeqCst);
            let mut shares = self.shares.lock().unwrap();
            let detail = shares
                .iter_mut()
                .find(|item| item.record.id == *id && item.record.status == ShareStatus::Active)
                .ok_or(ShareNotFound)?;
            detail.record.expiration_display_label = Some(expiration.display_label());
            if self.unknown.load(SeqCst) {
                Err(MutationUnknown)
            } else {
                Ok(detail.clone())
            }
        })
    }
    fn revoke<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [ShareId],
    ) -> ShareFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.writes.fetch_add(1, SeqCst);
            let mut shares = self.shares.lock().unwrap();
            if ids
                .iter()
                .any(|id| !shares.iter().any(|item| item.record.id == *id))
            {
                return Err(ShareNotFound);
            }
            let results = ids
                .iter()
                .map(|id| {
                    shares
                        .iter_mut()
                        .find(|item| item.record.id == *id)
                        .unwrap()
                        .record
                        .status = ShareStatus::Revoked;
                    result(&id.0, "照片", MutationOutcome::Succeeded)
                })
                .collect();
            if self.unknown.load(SeqCst) {
                Err(MutationUnknown)
            } else {
                Ok(results)
            }
        })
    }
    fn resolve<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
        _: Option<&'a str>,
    ) -> ShareFuture<'a, ResolveOutcome> {
        Box::pin(async {
            Ok(ResolveOutcome::Ok(ExternalShareSnapshot {
                title_label: Some("隐私标题".into()),
                items: ["first", "second"]
                    .into_iter()
                    .map(|item| SharedFileItem {
                        id: item.into(),
                        name: item.into(),
                        kind: "file".into(),
                        size_bytes: None,
                    })
                    .collect(),
            }))
        })
    }
    fn save<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
        _: Option<&'a str>,
        ids: &'a [String],
        _: Option<&'a EntryId>,
    ) -> ShareFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.writes.fetch_add(1, SeqCst);
            let unknown = self.unknown.load(SeqCst);
            let mut saved = self.saved.lock().unwrap();
            for (index, id) in ids.iter().enumerate() {
                if !unknown || index == 0 {
                    saved.push(drive_item(&format!("new-{id}"), id));
                }
            }
            if unknown {
                return Err(MutationUnknown);
            }
            Ok(ids
                .iter()
                .map(|id| result(id, id, MutationOutcome::Succeeded))
                .collect())
        })
    }
}

fn result(id: &str, name: &str, outcome: MutationOutcome) -> BatchItemResult {
    BatchItemResult {
        entry_id: EntryId(id.into()),
        name: name.into(),
        outcome,
        final_name: None,
        code: None,
        receipt: None,
    }
}

struct Fixture {
    session: Arc<SessionService>,
    share: Arc<ShareService>,
    identity: Arc<Identity>,
    probe: Arc<Probe>,
}
impl Fixture {
    fn new() -> Self {
        let mut wired = vec![
            (LOGIN_OPERATION, AdapterKind::Fake),
            (LIST_OPERATION, AdapterKind::Fake),
            (GET_OPERATION, AdapterKind::Fake),
        ];
        wired.extend(SHARE_OPERATIONS.map(|operation| (operation, AdapterKind::Fake)));
        let caps = Arc::new(
            CapabilityService::new(
                include_str!("../../../specs/providers/pikpak/catalog.json"),
                &wired,
            )
            .unwrap(),
        );
        let identity = Arc::new(Identity::default());
        let session = Arc::new(SessionService::new(
            "share-test".into(),
            caps.clone(),
            Some(identity.clone()),
            identity.clone(),
        ));
        let probe = Arc::new(Probe::default());
        let drive = Arc::new(DriveService::new(
            caps.clone(),
            session.clone(),
            Some(probe.clone()),
        ));
        let sequence = AtomicUsize::new(0);
        let share = Arc::new(ShareService::new(
            caps,
            session.clone(),
            drive,
            Some(probe.clone()),
            Arc::new(move || Some(format!("ticket-{}", sequence.fetch_add(1, SeqCst)))),
        ));
        Self {
            session,
            share,
            identity,
            probe,
        }
    }

    async fn login(&self, scope: &str) -> String {
        *self.identity.account.lock().unwrap() = scope.into();
        let login = self.session.start_login().await.unwrap();
        self.session.run_login(&login.attempt_id).await;
        self.session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id
    }

    async fn logout(&self, id: &str) {
        self.session
            .logout(LogoutInput {
                expected_session_id: Some(id.into()),
                ..Default::default()
            })
            .await
            .unwrap();
        self.share.clear_ended_session();
    }
}

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).into()).collect()
}
fn days(days: u16) -> ShareExpiration {
    ShareExpiration::Days { days }
}
fn query() -> ShareListQuery {
    ShareListQuery {
        cursor: None,
        filter: ShareStatusFilter::All,
        sort: ShareSort::Created,
    }
}

#[tokio::test]
async fn create_update_replay_normalizes_ids_and_validates_expiration() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    for expiration in [days(0), days(366)] {
        assert_eq!(
            fixture
                .share
                .create(&session, "invalid", ids(&["one"]), expiration.clone(), true)
                .await,
            Err(InvalidInput)
        );
        assert_eq!(
            fixture
                .share
                .update(&session, "invalid", ShareId("x".into()), expiration)
                .await,
            Err(InvalidInput)
        );
    }
    assert_eq!(fixture.probe.writes.load(SeqCst), 0);
    let first = fixture
        .share
        .create(&session, "same", ids(&["one", "two", "one"]), days(1), true);
    let second = fixture
        .share
        .create(&session, "same", ids(&["two", "one"]), days(1), true);
    let (first, second) = tokio::join!(first, second);
    let detail = first.unwrap();
    assert_eq!(detail, second.unwrap());
    assert_eq!(fixture.probe.writes.load(SeqCst), 1);
    assert_eq!(
        fixture
            .share
            .create(&session, "same", ids(&["one"]), days(1), true)
            .await,
        Err(RequestConflict)
    );
    assert_eq!(
        fixture.share.list(&session, query()).await.unwrap().items[0].id,
        detail.record.id
    );
    assert_eq!(
        fixture
            .share
            .get(&session, detail.record.id.clone())
            .await
            .unwrap(),
        detail
    );
    let updated = fixture
        .share
        .update(&session, "update", detail.record.id.clone(), days(365))
        .await
        .unwrap();
    assert_eq!(updated.id, detail.record.id);
    assert_eq!(
        fixture
            .share
            .update(&session, "update", detail.record.id, days(365))
            .await
            .unwrap(),
        updated
    );
    assert_eq!(fixture.probe.writes.load(SeqCst), 2);
    assert_eq!(updated.expiration_display_label.as_deref(), Some("365 天"));
}

#[tokio::test]
async fn redacts_debug_and_reconciles_create_without_resubmission() {
    for ambiguous in [false, true] {
        let fixture = Fixture::new();
        let session = fixture.login("first").await;
        fixture.probe.unknown.store(true, SeqCst);
        fixture.probe.ambiguous.store(ambiguous, SeqCst);
        for _ in 0..2 {
            assert_eq!(
                fixture
                    .share
                    .create(
                        &session,
                        "lost",
                        ids(&["one"]),
                        ShareExpiration::Forever,
                        true
                    )
                    .await,
                Err(MutationUnknown)
            );
        }
        let receipt = fixture.share.pending_receipt(&session, "lost").unwrap();
        assert_eq!(fixture.probe.writes.load(SeqCst), 1);
        let outcome = fixture
            .share
            .reconcile(&session, receipt.clone())
            .await
            .unwrap();
        if ambiguous {
            assert!(matches!(outcome, ReconcileOutcome::Unresolved { .. }));
        } else {
            let ReconcileOutcome::Resolved { results } = outcome else {
                panic!("missing resolved result");
            };
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            let detail = fixture
                .share
                .get(&session, ShareId(results[0].entry_id.0.clone()))
                .await
                .unwrap();
            let debug = format!("{detail:?}");
            assert!(!debug.contains("example.invalid") && !debug.contains("TEST-code"));
        }
        let snapshot = fixture
            .share
            .resolve(&session, "DEMO-external", None)
            .await
            .unwrap();
        assert!(!format!("{snapshot:?}").contains("隐私标题"));
        assert_eq!(fixture.probe.writes.load(SeqCst), 1);
        fixture.logout(&session).await;
        assert_eq!(
            fixture.share.reconcile(&session, receipt).await,
            Err(OperationNotFound)
        );
    }
}

#[tokio::test]
async fn save_retains_failed_and_successful_items_and_replays_without_writing() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.unknown.store(true, SeqCst);
    fixture
        .probe
        .saved
        .lock()
        .unwrap()
        .push(drive_item("preexisting", "second"));
    for _ in 0..2 {
        assert!(matches!(
            fixture
                .share
                .save(
                    &session,
                    "save",
                    "DEMO-external",
                    Some("test-code"),
                    ids(&["first", "second"]),
                    None
                )
                .await,
            Err(MutationUnknown)
        ));
    }
    assert!(matches!(
        fixture
            .share
            .save(
                &session,
                "save",
                "DEMO-external",
                Some("different"),
                ids(&["first", "second"]),
                None
            )
            .await,
        Err(RequestConflict)
    ));
    let receipt = fixture.share.pending_receipt(&session, "save").unwrap();
    let ReconcileOutcome::Resolved { results } =
        fixture.share.reconcile(&session, receipt).await.unwrap()
    else {
        panic!("expected a fully observed directory");
    };
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(results[1].outcome, MutationOutcome::Failed);
    assert_eq!(fixture.probe.writes.load(SeqCst), 1);
    fixture.probe.unknown.store(false, SeqCst);
    for _ in 0..2 {
        assert!(
            fixture
                .share
                .save(
                    &session,
                    "retry",
                    "DEMO-external",
                    None,
                    ids(&["second"]),
                    None
                )
                .await
                .is_ok()
        );
    }
    assert_eq!(fixture.probe.writes.load(SeqCst), 2);
}

#[tokio::test]
async fn revoke_is_session_bound_and_consumed_for_success_and_failure() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let detail = fixture
        .share
        .create(
            &session,
            "new",
            ids(&["one"]),
            ShareExpiration::Forever,
            false,
        )
        .await
        .unwrap();
    let id = detail.record.id.0.clone();
    let first = fixture
        .share
        .issue_revoke_confirmation(&session, vec![id.clone(), id.clone()])
        .unwrap();
    assert_eq!(first.share_ids, vec![detail.record.id.clone()]);
    let other = fixture
        .share
        .issue_revoke_confirmation(&session, ids(&["missing"]))
        .unwrap();
    assert_eq!(
        fixture.share.revoke(&session, &first.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(
        fixture.share.revoke(&session, &other.token).await,
        Err(ShareNotFound)
    );
    assert_eq!(
        fixture.share.revoke(&session, &other.token).await,
        Err(ConfirmationInvalidated)
    );
    let token = fixture
        .share
        .issue_revoke_confirmation(&session, vec![id.clone()])
        .unwrap()
        .token;
    assert_eq!(
        fixture.share.revoke(&session, &token).await.unwrap()[0].outcome,
        MutationOutcome::Succeeded
    );
    assert_eq!(
        fixture.share.revoke(&session, &token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(
        fixture
            .share
            .update(&session, "cannot-update", detail.record.id, days(14))
            .await,
        Err(ShareNotFound)
    );
    let old = fixture
        .share
        .issue_revoke_confirmation(&session, vec![id])
        .unwrap();
    fixture.logout(&session).await;
    let newer = fixture.login("second").await;
    assert_eq!(
        fixture.share.revoke(&newer, &old.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(fixture.probe.writes.load(SeqCst), 4);
}

#[tokio::test]
async fn cursor_is_opaque_and_binds_filter_sort_chain_and_session() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let first_query = ShareListQuery {
        filter: ShareStatusFilter::Active,
        ..query()
    };
    let token = fixture
        .share
        .list(&session, first_query.clone())
        .await
        .unwrap()
        .next_cursor;
    assert_ne!(token.as_deref(), Some("upstream-fixture"));
    let continuation = ShareListQuery {
        cursor: token.clone(),
        ..first_query.clone()
    };
    let duplicate = fixture
        .share
        .list(&session, continuation.clone())
        .await
        .unwrap();
    assert_eq!(duplicate.next_cursor, token);
    for invalid in [
        ShareListQuery {
            cursor: token.clone(),
            ..query()
        },
        ShareListQuery {
            cursor: token,
            sort: ShareSort::Modified,
            ..first_query.clone()
        },
    ] {
        assert_eq!(
            fixture.share.list(&session, invalid).await,
            Err(InvalidInput)
        );
    }
    for _ in 0..16 {
        fixture
            .share
            .list(&session, first_query.clone())
            .await
            .unwrap();
    }
    assert_eq!(
        fixture.share.list(&session, continuation.clone()).await,
        Err(InvalidInput)
    );
    fixture.logout(&session).await;
    let newer = fixture.login("second").await;
    assert_eq!(
        fixture.share.list(&newer, continuation).await,
        Err(InvalidInput)
    );
}

#[tokio::test]
async fn old_success_cannot_commit_after_session_switch() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.late.store(true, SeqCst);
    let service = fixture.share.clone();
    let old = session.clone();
    let request = tokio::spawn(async move {
        service
            .create(
                &old,
                "late",
                ids(&["item"]),
                ShareExpiration::Forever,
                false,
            )
            .await
    });
    fixture.probe.entered.notified().await;
    fixture.logout(&session).await;
    let new = fixture.login("second").await;
    fixture.probe.late.store(false, SeqCst);
    fixture.probe.release.notify_one();
    assert_eq!(request.await.unwrap(), Err(SessionChanged));
    assert_eq!(
        fixture.share.pending_receipt(&new, "late"),
        Err(OperationNotFound)
    );
    assert!(
        fixture
            .share
            .create(
                &new,
                "late",
                ids(&["item"]),
                ShareExpiration::Forever,
                false
            )
            .await
            .is_ok()
    );
    assert_eq!(fixture.probe.writes.load(SeqCst), 2);
    assert_eq!(
        fixture
            .share
            .reconcile(&new, MutationReceiptId("unknown".into()))
            .await,
        Err(OperationNotFound)
    );
}

#[tokio::test]
async fn clipboard_settlement_is_stable_and_unknown_revoke_is_read_only() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let created = fixture
        .share
        .create(
            &session,
            "create",
            ids(&["one"]),
            ShareExpiration::Forever,
            false,
        )
        .await
        .unwrap();
    assert!(
        !fixture
            .share
            .copy_creation_once(&session, "create", || false)
            .unwrap()
    );
    assert!(
        !fixture
            .share
            .copy_creation_once(&session, "create", || panic!("clipboard already attempted"))
            .unwrap()
    );
    let ticket = fixture
        .share
        .issue_revoke_confirmation(&session, vec![created.record.id.0])
        .unwrap();
    fixture.probe.unknown.store(true, SeqCst);
    let result = fixture.share.revoke(&session, &ticket.token).await.unwrap();
    assert_eq!(result[0].outcome, MutationOutcome::Unknown);
    let receipt = result[0].receipt.clone().unwrap();
    let ReconcileOutcome::Resolved { results } =
        fixture.share.reconcile(&session, receipt).await.unwrap()
    else {
        panic!("expected read-only observation of revoked share");
    };
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(
        fixture.share.revoke(&session, &ticket.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(fixture.probe.writes.load(SeqCst), 2);
}

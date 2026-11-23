use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{
        DriveFuture, DriveRemote, DriveService, GET_OPERATION, LIST_OPERATION, ReconcileOutcome,
    },
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, LogoutInput, PortResult,
        SessionService, StoredCredential,
    },
    trash::{
        EmptyResult, TRASH_EMPTY_OPERATION, TRASH_LIST_OPERATION, TRASH_PURGE_OPERATION,
        TRASH_REMOVE_OPERATION, TRASH_RESTORE_OPERATION, TokenSource, TrashFuture, TrashRemote,
        TrashService,
    },
};
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveAncestor, DriveEntry, DriveEntryDetail, DrivePage, EntryCategory,
        EntryId, EntryKind, MutationOutcome, MutationReceiptId,
    },
    error::DomainError::{self, *},
    session::{AccountScope, AttemptId},
    trash::{
        ConfirmationScope, ConfirmationTicket, EmptyOutcome, RestoreOutcome, TrashEntry,
        TrashListQuery, TrashPage,
    },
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

#[derive(Default)]
struct DriveSpy {
    details: Mutex<HashMap<String, DriveEntryDetail>>,
    pages: Mutex<VecDeque<Result<DrivePage, DomainError>>>,
}

impl DriveSpy {
    fn set_detail(&self, id: &str, detail: DriveEntryDetail) {
        self.details.lock().unwrap().insert(id.into(), detail);
    }

    fn queue_page(&self, result: Result<DrivePage, DomainError>) {
        self.pages.lock().unwrap().push_back(result);
    }
}

impl DriveRemote for DriveSpy {
    fn list_directory<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a mypikpak_domain::drive::DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            self.pages
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(DrivePage {
                    items: vec![],
                    next_cursor: None,
                }))
        })
    }
    fn get_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async move {
            self.details
                .lock()
                .unwrap()
                .get(&id.0)
                .cloned()
                .ok_or(DriveNotFound)
        })
    }
    fn create_folder<'a>(
        &'a self,
        _: &'a AccountScope,
        _: Option<&'a EntryId>,
        _: &'a str,
    ) -> DriveFuture<'a, mypikpak_domain::drive::FolderCreateOutcome> {
        Box::pin(async { Err(DriveTimeout) })
    }
    fn rename_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a EntryId,
        _: &'a str,
    ) -> DriveFuture<'a, mypikpak_domain::drive::RenameOutcome> {
        Box::pin(async { Err(DriveTimeout) })
    }
    fn set_starred<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a [EntryId],
        _: bool,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async { Err(DriveTimeout) })
    }
    fn move_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async { Err(DriveTimeout) })
    }
    fn copy_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async { Err(DriveTimeout) })
    }
}

#[derive(Default)]
struct TrashSpy {
    calls: Mutex<Vec<&'static str>>,
    remove_ids: Mutex<Vec<Vec<String>>>,
    purge_ids: Mutex<Vec<Vec<String>>>,
    pages: Mutex<VecDeque<Result<TrashPage, DomainError>>>,
    removes: Mutex<VecDeque<Result<Vec<BatchItemResult>, DomainError>>>,
    restores: Mutex<VecDeque<Result<RestoreOutcome, DomainError>>>,
    purges: Mutex<VecDeque<Result<Vec<BatchItemResult>, DomainError>>>,
    empties: Mutex<VecDeque<Result<EmptyOutcome, DomainError>>>,
}

impl TrashSpy {
    fn queue_page(&self, result: Result<TrashPage, DomainError>) {
        self.pages.lock().unwrap().push_back(result);
    }
    fn queue_remove(&self, result: Result<Vec<BatchItemResult>, DomainError>) {
        self.removes.lock().unwrap().push_back(result);
    }
    fn queue_restore(&self, result: Result<RestoreOutcome, DomainError>) {
        self.restores.lock().unwrap().push_back(result);
    }
    fn queue_purge(&self, result: Result<Vec<BatchItemResult>, DomainError>) {
        self.purges.lock().unwrap().push_back(result);
    }
    fn queue_empty(&self, result: Result<EmptyOutcome, DomainError>) {
        self.empties.lock().unwrap().push_back(result);
    }
    fn remove_ids(&self) -> Vec<Vec<String>> {
        self.remove_ids.lock().unwrap().clone()
    }
    fn purge_ids(&self) -> Vec<Vec<String>> {
        self.purge_ids.lock().unwrap().clone()
    }
    fn call_count(&self, kind: &str) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| **call == kind)
            .count()
    }
}

impl TrashRemote for TrashSpy {
    fn move_to_trash<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("remove");
            self.remove_ids
                .lock()
                .unwrap()
                .push(ids.iter().map(|id| id.0.clone()).collect());
            self.removes
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(vec![]))
        })
    }
    fn list_trash<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a TrashListQuery,
    ) -> TrashFuture<'a, TrashPage> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("list");
            self.pages
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(TrashPage {
                    items: vec![],
                    next_cursor: None,
                }))
        })
    }
    fn restore_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> TrashFuture<'a, RestoreOutcome> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("restore");
            self.restores
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(RestoreOutcome::Restored(vec![])))
        })
    }
    fn delete_permanently<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("purge");
            self.purge_ids
                .lock()
                .unwrap()
                .push(ids.iter().map(|id| id.0.clone()).collect());
            self.purges
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(vec![]))
        })
    }
    fn empty_trash<'a>(&'a self, _: &'a AccountScope) -> TrashFuture<'a, EmptyOutcome> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("empty");
            self.empties
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(EmptyOutcome {
                    deleted_total_count: 0,
                }))
        })
    }
}

struct Fixture {
    identity: Arc<Identity>,
    session: Arc<SessionService>,
    trash: Arc<TrashService>,
    spy: Arc<TrashSpy>,
    drive_spy: Arc<DriveSpy>,
}

impl Fixture {
    fn new(trash_enabled: bool) -> Self {
        let mut wired = vec![(LOGIN_OPERATION, AdapterKind::Fake)];
        if trash_enabled {
            wired.extend([
                (LIST_OPERATION, AdapterKind::Fake),
                (GET_OPERATION, AdapterKind::Fake),
                (TRASH_REMOVE_OPERATION, AdapterKind::Fake),
                (TRASH_LIST_OPERATION, AdapterKind::Fake),
                (TRASH_RESTORE_OPERATION, AdapterKind::Fake),
                (TRASH_PURGE_OPERATION, AdapterKind::Fake),
                (TRASH_EMPTY_OPERATION, AdapterKind::Fake),
            ]);
        }
        let capabilities = Arc::new(
            CapabilityService::new(
                include_str!("../../../specs/providers/pikpak/catalog.json"),
                &wired,
            )
            .unwrap(),
        );
        let identity = Arc::new(Identity::default());
        let session = Arc::new(SessionService::new(
            "trash-test".into(),
            capabilities.clone(),
            Some(identity.clone()),
            identity.clone(),
        ));
        let drive_spy = Arc::new(DriveSpy::default());
        let drive = Arc::new(DriveService::new(
            capabilities.clone(),
            session.clone(),
            Some(drive_spy.clone()),
        ));
        let spy = Arc::new(TrashSpy::default());
        let counter = Arc::new(Mutex::new(0usize));
        let token_source: TokenSource = Arc::new(move || {
            let mut n = counter.lock().unwrap();
            *n += 1;
            Some(format!("token-{n}"))
        });
        let trash = Arc::new(TrashService::new(
            capabilities,
            session.clone(),
            drive,
            Some(spy.clone()),
            token_source,
        ));
        Self {
            identity,
            session,
            trash,
            spy,
            drive_spy,
        }
    }

    async fn login(&self, account: &str) -> String {
        *self.identity.account.lock().unwrap() = account.into();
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
    }
}

fn eid(id: &str) -> EntryId {
    EntryId(id.into())
}

fn ok(id: &str, name: &str, outcome: MutationOutcome) -> BatchItemResult {
    BatchItemResult {
        entry_id: eid(id),
        name: name.into(),
        outcome,
        final_name: None,
        code: None,
        receipt: None,
    }
}

fn trash_item(id: &str, name: &str) -> TrashEntry {
    TrashEntry {
        id: eid(id),
        name: name.into(),
        kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes: None,
        deleted_at: None,
        original_parent_id: None,
        original_path_label: "全部文件".into(),
        retention_label: None,
    }
}

fn page(items: Vec<TrashEntry>, next: Option<String>) -> TrashPage {
    TrashPage {
        items,
        next_cursor: next,
    }
}

fn script_discovery(spy: &TrashSpy, counts: &[usize]) {
    let total = counts.len();
    for (index, count) in counts.iter().enumerate() {
        let items = (0..*count)
            .map(|n| trash_item(&format!("t{index}-{n}"), &format!("t{index}-{n}")))
            .collect();
        let next = (index + 1 < total).then(|| format!("d{index}"));
        spy.queue_page(Ok(page(items, next)));
    }
}

fn tail(cursor: &str) -> TrashListQuery {
    TrashListQuery {
        cursor: Some(cursor.into()),
        ..Default::default()
    }
}

fn drive_detail(id: &str, name: &str, parent: Option<&str>) -> DriveEntryDetail {
    DriveEntryDetail {
        entry: DriveEntry {
            id: eid(id),
            name: name.into(),
            kind: EntryKind::File,
            category: EntryCategory::Doc,
            size_bytes: Some(1),
            modified_at: None,
            starred: false,
        },
        location_path: parent
            .into_iter()
            .map(|p| DriveAncestor {
                id: Some(eid(p)),
                name: p.into(),
            })
            .collect(),
        created_at: None,
        folder_stats: None,
    }
}

#[tokio::test]
async fn cursor_chain_matches_drive_semantics() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    // First list lazily discovers the scope, then pages through a chain.
    script_discovery(&f.spy, &[1, 1]);
    f.spy.queue_page(Ok(page(vec![], Some("up-1".into()))));
    let head = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(head.scope.discovered_total_count, 2);
    let k1 = head.page.next_cursor.unwrap();

    // Repeating the same reference is stable and reaches the same upstream.
    f.spy.queue_page(Ok(page(vec![], Some("up-1".into()))));
    let repeated = f.trash.list_trash(&id, tail(&k1)).await.unwrap();
    assert_eq!(repeated.page.next_cursor, Some(k1.clone()));

    // The chain accepts at most 4096 upstream cursors.
    for n in 2..=4096 {
        f.spy.queue_page(Ok(page(vec![], Some(format!("up-{n}")))));
    }
    let mut k = k1;
    for _ in 2..=4096 {
        k = f
            .trash
            .list_trash(&id, tail(&k))
            .await
            .unwrap()
            .page
            .next_cursor
            .unwrap();
    }
    f.spy.queue_page(Ok(page(vec![], Some("up-4097".into()))));
    assert_eq!(
        f.trash.list_trash(&id, tail(&k)).await,
        Err(DrivePaginationLimit)
    );
    let calls = f.spy.call_count("list");
    assert_eq!(
        f.trash.list_trash(&id, tail(&k)).await,
        Err(DrivePaginationLimit)
    );
    assert_eq!(f.spy.call_count("list"), calls);

    // Switching accounts clears the chain registry.
    f.logout(&id).await;
    let b = f.login("B").await;
    assert_eq!(f.trash.list_trash(&b, tail(&k)).await, Err(InvalidInput));
    assert_eq!(f.spy.call_count("list"), calls);
    script_discovery(&f.spy, &[1]);
    f.spy.queue_page(Ok(page(vec![], None)));
    let fresh = f
        .trash
        .list_trash(&b, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(fresh.scope.discovered_total_count, 1);
    assert_eq!(fresh.page.next_cursor, None);
}

#[tokio::test]
async fn discovery_scope_boundaries_raise_trash_scope_limit() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    // More than 64 pages is refused.
    for n in 0..64 {
        f.spy.queue_page(Ok(page(vec![], Some(format!("c{n}")))));
    }
    assert_eq!(
        f.trash
            .issue_confirmation(
                &id,
                ConfirmationScope::EmptyAll {
                    discovered_total_count: 0,
                    scope_epoch: 0,
                },
            )
            .await,
        Err(TrashScopeLimit)
    );
    assert_eq!(f.spy.call_count("list"), 64);

    // A repeated upstream cursor is refused.
    f.spy.queue_page(Ok(page(vec![], Some("dup".into()))));
    f.spy.queue_page(Ok(page(vec![], Some("dup".into()))));
    assert_eq!(
        f.trash
            .issue_confirmation(
                &id,
                ConfirmationScope::EmptyAll {
                    discovered_total_count: 0,
                    scope_epoch: 0,
                },
            )
            .await,
        Err(TrashScopeLimit)
    );
    assert_eq!(f.spy.call_count("list"), 66);

    // More than 100_000 discovered items is refused.
    for n in 0..64 {
        f.spy.queue_page(Ok(page(
            (0..1563)
                .map(|i| trash_item(&format!("x{n}-{i}"), "x"))
                .collect(),
            Some(format!("c{n}")),
        )));
    }
    assert_eq!(
        f.trash
            .issue_confirmation(
                &id,
                ConfirmationScope::EmptyAll {
                    discovered_total_count: 0,
                    scope_epoch: 0,
                },
            )
            .await,
        Err(TrashScopeLimit)
    );
    assert_eq!(f.spy.call_count("list"), 130);

    // A bounded discovery binds the observed count into the ticket.
    script_discovery(&f.spy, &[4, 3]);
    let ticket = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::EmptyAll {
                discovered_total_count: 0,
                scope_epoch: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        ticket.scope_binding,
        ConfirmationScope::EmptyAll {
            discovered_total_count: 7,
            scope_epoch: 0,
        }
    );
}

#[tokio::test]
async fn confirmation_tokens_bind_scope_single_use_and_evict_fifo() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    // DeleteSelected binds the sorted, deduplicated selection.
    let ticket = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("b"), eid("a"), eid("b")],
            },
        )
        .await
        .unwrap();
    assert_eq!(ticket.token, "token-1");
    assert_eq!(
        ticket.scope_binding,
        ConfirmationScope::DeleteSelected {
            target_ids: vec![eid("a"), eid("b")],
        }
    );
    f.spy.queue_page(Ok(page(
        vec![trash_item("a", "a"), trash_item("b", "b")],
        None,
    )));
    f.spy.queue_purge(Ok(vec![
        ok("a", "a", MutationOutcome::Succeeded),
        ok("b", "b", MutationOutcome::Succeeded),
    ]));
    let outcome = f
        .trash
        .delete_permanently(&id, &ticket.token)
        .await
        .unwrap();
    assert_eq!(outcome.results.len(), 2);
    assert_eq!(f.spy.purge_ids(), vec![vec!["a", "b"]]);
    assert_eq!(f.spy.call_count("purge"), 1);

    // Tokens are single-use: the replay is refused without provider calls.
    assert_eq!(
        f.trash.delete_permanently(&id, &ticket.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("purge"), 1);

    let first_selection = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("a")],
            },
        )
        .await
        .unwrap();
    f.trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("b")],
            },
        )
        .await
        .unwrap();
    assert_eq!(
        f.trash
            .delete_permanently(&id, &first_selection.token)
            .await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("purge"), 1);

    // The two execution commands refuse each other's tokens.
    let selected = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("a")],
            },
        )
        .await
        .unwrap();
    assert_eq!(
        f.trash.empty_trash(&id, &selected.token).await,
        Err(ConfirmationInvalidated)
    );
    script_discovery(&f.spy, &[1]);
    let all = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::EmptyAll {
                discovered_total_count: 0,
                scope_epoch: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        f.trash.delete_permanently(&id, &all.token).await,
        Err(ConfirmationInvalidated)
    );

    // Any trash-set mutation invalidates outstanding tokens.
    let stale = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("x")],
            },
        )
        .await
        .unwrap();
    f.drive_spy
        .set_detail("x", drive_detail("x", "x.pdf", None));
    f.spy
        .queue_remove(Ok(vec![ok("x", "x.pdf", MutationOutcome::Succeeded)]));
    f.trash
        .move_to_trash(&id, "r", vec![eid("x")])
        .await
        .unwrap();
    assert_eq!(
        f.trash.delete_permanently(&id, &stale.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("purge"), 1);

    // Tokens do not survive a session switch.
    let doomed = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("a")],
            },
        )
        .await
        .unwrap();
    f.logout(&id).await;
    let b = f.login("B").await;
    assert_eq!(
        f.trash.delete_permanently(&b, &doomed.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(
        f.trash.delete_permanently(&id, &doomed.token).await,
        Err(SessionChanged)
    );

    // The registry holds at most 128 tokens and evicts the oldest.
    let mut tickets: Vec<ConfirmationTicket> = Vec::new();
    for _ in 0..129 {
        tickets.push(
            f.trash
                .issue_confirmation(
                    &b,
                    ConfirmationScope::DeleteSelected {
                        target_ids: vec![eid("a")],
                    },
                )
                .await
                .unwrap(),
        );
    }
    assert_eq!(
        f.trash.delete_permanently(&b, &tickets[0].token).await,
        Err(ConfirmationInvalidated)
    );
    let last = tickets.pop().unwrap();
    f.spy.queue_page(Ok(page(vec![trash_item("a", "a")], None)));
    f.spy
        .queue_purge(Ok(vec![ok("a", "a", MutationOutcome::Succeeded)]));
    assert!(f.trash.delete_permanently(&b, &last.token).await.is_ok());
}

#[tokio::test]
async fn empty_all_binds_cross_page_count_and_rescans_before_execution() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    // Issue binds 7 items across two pages; execution re-scans and matches.
    script_discovery(&f.spy, &[4, 3]);
    let ticket = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::EmptyAll {
                discovered_total_count: 0,
                scope_epoch: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(ticket.token, "token-1");
    script_discovery(&f.spy, &[4, 3]);
    f.spy.queue_empty(Ok(EmptyOutcome {
        deleted_total_count: 7,
    }));
    let result = f.trash.empty_trash(&id, &ticket.token).await.unwrap();
    assert_eq!(
        result,
        EmptyResult {
            deleted_total_count: 7,
            new_scope_epoch: 1,
        }
    );
    assert_eq!(f.spy.call_count("empty"), 1);
    assert_eq!(
        f.trash.empty_trash(&id, &ticket.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("empty"), 1);

    // A scope change between issue and execution aborts with zero deletions.
    script_discovery(&f.spy, &[4, 3]);
    let changed = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::EmptyAll {
                discovered_total_count: 0,
                scope_epoch: 0,
            },
        )
        .await
        .unwrap();
    script_discovery(&f.spy, &[4, 4]);
    assert_eq!(
        f.trash.empty_trash(&id, &changed.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("empty"), 1);

    // A mutation after issue invalidates the bound epoch.
    script_discovery(&f.spy, &[2]);
    let same_count = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::EmptyAll {
                discovered_total_count: 0,
                scope_epoch: 0,
            },
        )
        .await
        .unwrap();
    f.spy.queue_page(Ok(page(
        vec![trash_item("t0-0", "same"), trash_item("other", "new")],
        None,
    )));
    assert_eq!(
        f.trash.empty_trash(&id, &same_count.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("empty"), 1);

    script_discovery(&f.spy, &[2]);
    let doomed = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::EmptyAll {
                discovered_total_count: 0,
                scope_epoch: 0,
            },
        )
        .await
        .unwrap();
    f.drive_spy
        .set_detail("x", drive_detail("x", "x.pdf", None));
    f.spy
        .queue_remove(Ok(vec![ok("x", "x.pdf", MutationOutcome::Succeeded)]));
    f.trash
        .move_to_trash(&id, "r", vec![eid("x")])
        .await
        .unwrap();
    assert_eq!(
        f.trash.empty_trash(&id, &doomed.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("empty"), 1);
}

#[tokio::test]
async fn restore_returns_both_branches_and_replays_by_request() {
    let f = Fixture::new(true);
    let id = f.login("A").await;
    script_discovery(&f.spy, &[2]);
    let head = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(head.scope.discovered_total_count, 2);

    // Normal restore settles scope and replays without new provider calls.
    let restored = vec![
        ok("a", "a.pdf", MutationOutcome::Succeeded),
        ok("b", "b.pdf", MutationOutcome::Succeeded),
    ];
    f.spy
        .queue_restore(Ok(RestoreOutcome::Restored(restored.clone())));
    let outcome = f
        .trash
        .restore_entries(&id, "r1", vec![eid("a"), eid("b")], None)
        .await
        .unwrap();
    assert_eq!(outcome, RestoreOutcome::Restored(restored.clone()));
    assert_eq!(
        f.trash
            .restore_entries(&id, "r1", vec![eid("a"), eid("b")], None)
            .await,
        Ok(outcome.clone())
    );
    assert_eq!(f.spy.call_count("restore"), 1);
    f.spy.queue_page(Ok(page(vec![], None)));
    let after = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(after.scope.discovered_total_count, 0);
    assert_eq!(after.scope.scope_epoch, 1);

    // The original-parent-missing branch passes through without scope changes.
    let missing = RestoreOutcome::OriginalParentMissing {
        missing_ids: vec![eid("a")],
        original_path_label: "全部文件/旧项目".into(),
    };
    f.spy.queue_page(Ok(page(vec![trash_item("a", "a")], None)));
    f.spy.queue_restore(Ok(missing.clone()));
    let outcome = f
        .trash
        .restore_entries(&id, "r2", vec![eid("a")], None)
        .await
        .unwrap();
    assert_eq!(outcome, missing);
    f.spy.queue_page(Ok(page(vec![], None)));
    let after = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(after.scope.scope_epoch, 1);
    assert_eq!(after.scope.discovered_total_count, 0);
}

#[tokio::test]
async fn remove_partial_failures_and_timeout_reconcile() {
    let f = Fixture::new(true);
    let id = f.login("A").await;
    script_discovery(&f.spy, &[2]);
    let head = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(head.scope.discovered_total_count, 2);
    f.drive_spy
        .set_detail("a", drive_detail("a", "a.pdf", None));
    f.drive_spy
        .set_detail("b", drive_detail("b", "b.pdf", None));

    // Per-item outcomes pass through as reported.
    let partial = vec![
        ok("a", "a.pdf", MutationOutcome::Succeeded),
        ok("b", "b.pdf", MutationOutcome::Failed),
    ];
    f.spy.queue_remove(Ok(partial.clone()));
    assert_eq!(
        f.trash
            .move_to_trash(&id, "r1", vec![eid("a"), eid("b")])
            .await,
        Ok(partial.clone())
    );
    assert_eq!(f.spy.remove_ids(), vec![vec!["a", "b"]]);
    assert_eq!(
        f.trash
            .move_to_trash(&id, "r1", vec![eid("a"), eid("b")])
            .await,
        Ok(partial)
    );
    assert_eq!(f.spy.call_count("remove"), 1);
    f.spy.queue_page(Ok(page(vec![], None)));
    let after = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(after.scope.discovered_total_count, 3);
    assert_eq!(after.scope.scope_epoch, 1);

    // A timeout surfaces MutationUnknown and reconciles per item.
    f.spy.queue_remove(Err(MutationUnknown));
    assert_eq!(
        f.trash
            .move_to_trash(&id, "r2", vec![eid("a"), eid("b")])
            .await,
        Err(MutationUnknown)
    );
    assert_eq!(
        f.trash.pending_receipt(&id, "missing"),
        Err(OperationNotFound)
    );
    let receipt = f.trash.pending_receipt(&id, "r2").unwrap();
    f.spy.queue_page(Ok(page(vec![trash_item("a", "a")], None)));
    match f.trash.reconcile(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[1].outcome, MutationOutcome::Failed);
        }
        other => panic!("expected resolved remove reconcile, got {other:?}"),
    }

    // An entry that cannot be reobserved stays unknown.
    f.spy.queue_remove(Err(MutationUnknown));
    assert_eq!(
        f.trash.move_to_trash(&id, "r3", vec![eid("c")]).await,
        Err(MutationUnknown)
    );
    let receipt3 = f.trash.pending_receipt(&id, "r3").unwrap();
    f.spy.queue_page(Ok(page(vec![], None)));
    match f.trash.reconcile(&id, &receipt3).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved remove reconcile, got {other:?}"),
    }
}

#[tokio::test]
async fn restore_timeout_reconciles_through_drive_observations() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    // Restored into a chosen target under a numbered name: gone from trash,
    // absent from its original parent, but present in the target walk.
    f.spy
        .queue_page(Ok(page(vec![trash_item("a", "a.pdf")], None)));
    f.spy.queue_restore(Err(MutationUnknown));
    assert_eq!(
        f.trash
            .restore_entries(&id, "r1", vec![eid("a")], Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt = f.trash.pending_receipt(&id, "r1").unwrap();
    f.spy.queue_page(Ok(page(vec![], None)));
    f.drive_spy.queue_page(Ok(DrivePage {
        items: vec![DriveEntry {
            id: eid("a"),
            name: "a(1).pdf".into(),
            kind: EntryKind::File,
            category: EntryCategory::Doc,
            size_bytes: Some(1),
            modified_at: None,
            starred: false,
        }],
        next_cursor: None,
    }));
    match f.trash.reconcile(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[0].final_name, Some("a(1).pdf".into()));
        }
        other => panic!("expected resolved restore-target reconcile, got {other:?}"),
    }

    // Restored into its original parent: gone from trash and present on drive.
    f.spy
        .queue_page(Ok(page(vec![trash_item("d", "d.pdf")], None)));
    f.spy.queue_restore(Err(MutationUnknown));
    assert_eq!(
        f.trash
            .restore_entries(&id, "r2", vec![eid("d")], None)
            .await,
        Err(MutationUnknown)
    );
    let receipt2 = f.trash.pending_receipt(&id, "r2").unwrap();
    f.drive_spy
        .set_detail("d", drive_detail("d", "d.pdf", Some("root")));
    f.spy.queue_page(Ok(page(vec![], None)));
    match f.trash.reconcile(&id, &receipt2).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
        }
        other => panic!("expected resolved restore reconcile, got {other:?}"),
    }

    // Still in trash: the restore failed.
    f.spy
        .queue_page(Ok(page(vec![trash_item("b", "b.pdf")], None)));
    f.spy.queue_restore(Err(MutationUnknown));
    assert_eq!(
        f.trash
            .restore_entries(&id, "r3", vec![eid("b")], None)
            .await,
        Err(MutationUnknown)
    );
    let receipt3 = f.trash.pending_receipt(&id, "r3").unwrap();
    f.spy
        .queue_page(Ok(page(vec![trash_item("b", "b.pdf")], None)));
    match f.trash.reconcile(&id, &receipt3).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Failed);
        }
        other => panic!("expected resolved restore-failure reconcile, got {other:?}"),
    }

    // No observation anywhere: unknown.
    f.spy
        .queue_page(Ok(page(vec![trash_item("c", "c.pdf")], None)));
    f.spy.queue_restore(Err(MutationUnknown));
    assert_eq!(
        f.trash
            .restore_entries(&id, "r4", vec![eid("c")], None)
            .await,
        Err(MutationUnknown)
    );
    let receipt4 = f.trash.pending_receipt(&id, "r4").unwrap();
    f.spy.queue_page(Ok(page(vec![], None)));
    match f.trash.reconcile(&id, &receipt4).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved restore reconcile, got {other:?}"),
    }
}

#[tokio::test]
async fn purge_and_empty_timeouts_reconcile_by_token() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    let ticket = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("a"), eid("b"), eid("c")],
            },
        )
        .await
        .unwrap();
    f.spy.queue_page(Ok(page(
        vec![
            trash_item("a", "a"),
            trash_item("b", "b"),
            trash_item("c", "c"),
        ],
        None,
    )));
    f.spy.queue_purge(Err(MutationUnknown));
    assert_eq!(
        f.trash.delete_permanently(&id, &ticket.token).await,
        Err(MutationUnknown)
    );
    let receipt = f.trash.pending_receipt(&id, &ticket.token).unwrap();
    f.drive_spy
        .set_detail("c", drive_detail("c", "c.pdf", None));
    f.spy.queue_page(Ok(page(vec![trash_item("a", "a")], None)));
    match f.trash.reconcile(&id, &receipt).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Failed);
            assert_eq!(results[1].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[2].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved purge reconcile, got {other:?}"),
    }

    // Empty reconcile resolves when the trash is observed empty.
    script_discovery(&f.spy, &[2, 1]);
    let ticket = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::EmptyAll {
                discovered_total_count: 0,
                scope_epoch: 0,
            },
        )
        .await
        .unwrap();
    script_discovery(&f.spy, &[2, 1]);
    f.spy.queue_empty(Err(MutationUnknown));
    assert_eq!(
        f.trash.empty_trash(&id, &ticket.token).await,
        Err(MutationUnknown)
    );
    let receipt = f.trash.pending_receipt(&id, &ticket.token).unwrap();
    f.spy.queue_page(Ok(page(vec![], None)));
    match f.trash.reconcile(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => assert!(results.is_empty()),
        other => panic!("expected resolved empty reconcile, got {other:?}"),
    }
    f.spy.queue_page(Ok(page(vec![], None)));
    let after = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(after.scope.discovered_total_count, 0);

    // An empty reconcile stays unresolved while items remain.
    script_discovery(&f.spy, &[1]);
    let ticket = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::EmptyAll {
                discovered_total_count: 0,
                scope_epoch: 0,
            },
        )
        .await
        .unwrap();
    script_discovery(&f.spy, &[1]);
    f.spy.queue_empty(Err(MutationUnknown));
    assert_eq!(
        f.trash.empty_trash(&id, &ticket.token).await,
        Err(MutationUnknown)
    );
    let receipt = f.trash.pending_receipt(&id, &ticket.token).unwrap();
    f.spy.queue_page(Ok(page(vec![trash_item("x", "x")], None)));
    match f.trash.reconcile(&id, &receipt).await {
        Ok(ReconcileOutcome::Unresolved { results }) => assert!(results.is_empty()),
        other => panic!("expected unresolved empty reconcile, got {other:?}"),
    }
}

#[tokio::test]
async fn validation_fences_guard_all_ports() {
    let f = Fixture::new(true);
    assert_eq!(
        f.trash.list_trash("", TrashListQuery::default()).await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.trash
            .list_trash("no-session", TrashListQuery::default())
            .await,
        Err(SessionChanged)
    );
    let id = f.login("A").await;
    assert_eq!(
        f.trash
            .list_trash(
                &id,
                TrashListQuery {
                    cursor: Some(" ".into()),
                    ..Default::default()
                },
            )
            .await,
        Err(InvalidInput)
    );
    let calls = f.spy.call_count("list");
    assert_eq!(
        f.trash.list_trash(&id, tail("bogus")).await,
        Err(InvalidInput)
    );
    assert_eq!(f.spy.call_count("list"), calls);
    assert_eq!(
        f.trash.move_to_trash(&id, " ", vec![eid("a")]).await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.trash.move_to_trash(&id, "r", vec![eid("")]).await,
        Err(InvalidInput)
    );
    let mut many = Vec::new();
    for n in 0..=128 {
        many.push(eid(&format!("e{n}")));
    }
    assert_eq!(
        f.trash.move_to_trash(&id, "r", many).await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.trash
            .restore_entries(&id, "r", vec![eid("a")], Some(eid("")))
            .await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.trash.delete_permanently(&id, " ").await,
        Err(InvalidInput)
    );
    assert_eq!(f.trash.empty_trash(&id, " ").await, Err(InvalidInput));
    assert_eq!(f.trash.pending_receipt(&id, " "), Err(InvalidInput));
    assert_eq!(f.trash.pending_receipt(&id, "nope"), Err(OperationNotFound));
    assert_eq!(
        f.trash
            .reconcile(&id, &MutationReceiptId("malformed".into()))
            .await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.trash
            .reconcile(&id, &MutationReceiptId(format!("{id}:99")))
            .await,
        Err(OperationNotFound)
    );
    assert_eq!(
        f.trash
            .reconcile(&id, &MutationReceiptId("foreign:1".into()))
            .await,
        Err(OperationNotFound)
    );

    // Without wired trash capabilities the ports refuse before any call.
    let disabled = Fixture::new(false);
    assert_eq!(
        disabled
            .trash
            .list_trash("x", TrashListQuery::default())
            .await,
        Err(UnsupportedCapability)
    );
    assert_eq!(
        disabled.trash.move_to_trash("x", "r", vec![eid("a")]).await,
        Err(UnsupportedCapability)
    );
    assert_eq!(
        disabled
            .trash
            .issue_confirmation(
                "x",
                ConfirmationScope::DeleteSelected {
                    target_ids: vec![eid("a")],
                },
            )
            .await,
        Err(UnsupportedCapability)
    );
    assert_eq!(
        disabled.trash.delete_permanently("x", "t").await,
        Err(UnsupportedCapability)
    );
    assert_eq!(
        disabled.trash.empty_trash("x", "t").await,
        Err(UnsupportedCapability)
    );
    assert_eq!(disabled.spy.call_count("list"), 0);
    assert_eq!(disabled.spy.call_count("remove"), 0);
    assert_eq!(disabled.spy.call_count("purge"), 0);
    assert_eq!(disabled.spy.call_count("empty"), 0);
}

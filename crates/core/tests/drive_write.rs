use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{
        COPY_OPERATION, CREATE_FOLDER_OPERATION, DriveFuture, DriveRemote, DriveService,
        GET_OPERATION, LIST_OPERATION, MOVE_OPERATION, RENAME_OPERATION, ReconcileOutcome,
        STAR_OPERATION,
    },
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, LogoutInput, PortResult,
        SessionService, StoredCredential,
    },
};
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveAncestor, DriveEntry, DriveEntryDetail, DrivePage, EntryCategory,
        EntryId, EntryKind, FolderCreateOutcome, MutationOutcome, MutationReceiptId, RenameOutcome,
    },
    error::DomainError::{self, *},
    session::{AccountScope, AttemptId},
};
use tokio::sync::oneshot;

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

type Gate = (oneshot::Sender<()>, oneshot::Receiver<()>);

#[derive(Default)]
struct Spy {
    calls: Mutex<Vec<&'static str>>,
    batch_ids: Mutex<Vec<Vec<String>>>,
    creates: Mutex<VecDeque<Result<FolderCreateOutcome, DomainError>>>,
    renames: Mutex<VecDeque<Result<RenameOutcome, DomainError>>>,
    batches: Mutex<VecDeque<Result<Vec<BatchItemResult>, DomainError>>>,
    details: Mutex<HashMap<String, DriveEntryDetail>>,
    pages: Mutex<VecDeque<Result<DrivePage, DomainError>>>,
    gate: Mutex<Option<Gate>>,
}

impl Spy {
    fn queue_create(&self, result: Result<FolderCreateOutcome, DomainError>) {
        self.creates.lock().unwrap().push_back(result);
    }

    fn queue_rename(&self, result: Result<RenameOutcome, DomainError>) {
        self.renames.lock().unwrap().push_back(result);
    }

    fn queue_batch(&self, result: Result<Vec<BatchItemResult>, DomainError>) {
        self.batches.lock().unwrap().push_back(result);
    }

    fn queue_page(&self, result: Result<DrivePage, DomainError>) {
        self.pages.lock().unwrap().push_back(result);
    }

    fn set_detail(&self, id: &str, detail: DriveEntryDetail) {
        self.details.lock().unwrap().insert(id.into(), detail);
    }

    fn remove_detail(&self, id: &str) {
        self.details.lock().unwrap().remove(id);
    }

    fn arm_gate(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered, observed) = oneshot::channel();
        let (release, resumed) = oneshot::channel();
        *self.gate.lock().unwrap() = Some((entered, resumed));
        (observed, release)
    }

    fn batch_ids(&self) -> Vec<Vec<String>> {
        self.batch_ids.lock().unwrap().clone()
    }

    fn write_count(&self) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| matches!(**call, "create" | "rename" | "star" | "move" | "copy"))
            .count()
    }

    async fn enter_gate(&self) {
        let gate = self.gate.lock().unwrap().take();
        if let Some((entered, release)) = gate {
            entered.send(()).unwrap();
            release.await.unwrap();
        }
    }
}

impl DriveRemote for Spy {
    fn list_directory<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a mypikpak_domain::drive::DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("list");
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
            self.calls.lock().unwrap().push("get");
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
        name: &'a str,
    ) -> DriveFuture<'a, FolderCreateOutcome> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("create");
            self.enter_gate().await;
            self.creates
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(FolderCreateOutcome::Created(entry(
                    name,
                    EntryKind::Folder,
                ))))
        })
    }
    fn rename_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a EntryId,
        new_name: &'a str,
    ) -> DriveFuture<'a, RenameOutcome> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("rename");
            self.enter_gate().await;
            self.renames
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(RenameOutcome::Renamed(entry(new_name, EntryKind::File))))
        })
    }
    fn set_starred<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
        _: bool,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("star");
            self.batch_ids
                .lock()
                .unwrap()
                .push(ids.iter().map(|id| id.0.clone()).collect());
            self.enter_gate().await;
            self.batches
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(vec![]))
        })
    }
    fn move_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("move");
            self.batch_ids
                .lock()
                .unwrap()
                .push(ids.iter().map(|id| id.0.clone()).collect());
            self.enter_gate().await;
            self.batches
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(vec![]))
        })
    }
    fn copy_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("copy");
            self.batch_ids
                .lock()
                .unwrap()
                .push(ids.iter().map(|id| id.0.clone()).collect());
            self.enter_gate().await;
            self.batches
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(vec![]))
        })
    }
}

fn entry(name: &str, kind: EntryKind) -> DriveEntry {
    DriveEntry {
        id: EntryId(name.into()),
        name: name.into(),
        kind,
        category: EntryCategory::Other,
        size_bytes: None,
        modified_at: None,
        starred: false,
    }
}

fn detail(
    id: &str,
    name: &str,
    kind: EntryKind,
    starred: bool,
    parent: Option<&str>,
) -> DriveEntryDetail {
    DriveEntryDetail {
        entry: DriveEntry {
            id: EntryId(id.into()),
            name: name.into(),
            kind,
            category: EntryCategory::Doc,
            size_bytes: Some(1),
            modified_at: None,
            starred,
        },
        location_path: parent
            .into_iter()
            .map(|p| DriveAncestor {
                id: Some(EntryId(p.into())),
                name: p.into(),
            })
            .collect(),
        created_at: None,
        folder_stats: None,
    }
}

fn ok(id: &str, name: &str, outcome: MutationOutcome) -> BatchItemResult {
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
    identity: Arc<Identity>,
    session: Arc<SessionService>,
    drive: Arc<DriveService>,
    spy: Arc<Spy>,
}

impl Fixture {
    fn new() -> Self {
        let wired = vec![
            (LOGIN_OPERATION, AdapterKind::Fake),
            (LIST_OPERATION, AdapterKind::Fake),
            (GET_OPERATION, AdapterKind::Fake),
            (CREATE_FOLDER_OPERATION, AdapterKind::Fake),
            (RENAME_OPERATION, AdapterKind::Fake),
            (STAR_OPERATION, AdapterKind::Fake),
            (MOVE_OPERATION, AdapterKind::Fake),
            (COPY_OPERATION, AdapterKind::Fake),
        ];
        let capabilities = Arc::new(
            CapabilityService::new(
                include_str!("../../../specs/providers/pikpak/catalog.json"),
                &wired,
            )
            .unwrap(),
        );
        let identity = Arc::new(Identity::default());
        let session = Arc::new(SessionService::new(
            "write-test".into(),
            capabilities.clone(),
            Some(identity.clone()),
            identity.clone(),
        ));
        let spy = Arc::new(Spy::default());
        let drive = Arc::new(DriveService::new(
            capabilities,
            session.clone(),
            Some(spy.clone()),
        ));
        Self {
            identity,
            session,
            drive,
            spy,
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

#[tokio::test]
async fn name_validation_rejects_dirty_names_and_conflict_suggestions_replay() {
    let f = Fixture::new();
    let id = f.login("A").await;
    for dirty in ["", " ", ".", "..", "a/b", "a\\b", "a\nb", "a\rb", "a\tb"] {
        assert_eq!(
            f.drive.create_folder(&id, "r1", None, dirty.into()).await,
            Err(InvalidInput)
        );
        assert_eq!(
            f.drive
                .rename_entry(&id, "r1", eid("a"), dirty.into())
                .await,
            Err(InvalidInput)
        );
    }
    assert_eq!(f.spy.write_count(), 0);

    f.spy.queue_create(Ok(FolderCreateOutcome::NameConflict {
        suggested_name: "新建文件夹(1)".into(),
    }));
    let conflict = FolderCreateOutcome::NameConflict {
        suggested_name: "新建文件夹(1)".into(),
    };
    assert_eq!(
        f.drive
            .create_folder(&id, "r1", None, "新建文件夹".into())
            .await,
        Ok(conflict.clone())
    );
    assert_eq!(f.spy.write_count(), 1);
    // Same requestId and params replay the recorded outcome with zero extra calls.
    assert_eq!(
        f.drive
            .create_folder(&id, "r1", None, "新建文件夹".into())
            .await,
        Ok(conflict)
    );
    assert_eq!(f.spy.write_count(), 1);

    f.spy.queue_rename(Ok(RenameOutcome::NameConflict {
        suggested_name: "拍摄清单(1).pdf".into(),
    }));
    assert_eq!(
        f.drive
            .rename_entry(&id, "r2", eid("a"), "拍摄清单.pdf".into())
            .await,
        Ok(RenameOutcome::NameConflict {
            suggested_name: "拍摄清单(1).pdf".into(),
        })
    );
    assert_eq!(f.spy.write_count(), 2);
}

#[tokio::test]
async fn request_replay_zero_calls_and_conflicting_params_are_rejected() {
    let f = Fixture::new();
    let id = f.login("A").await;
    let ids = vec![eid("a"), eid("b")];
    let first = vec![
        ok("a", "a.pdf", MutationOutcome::Succeeded),
        ok("b", "b.pdf", MutationOutcome::Failed),
    ];
    f.spy.queue_batch(Ok(first.clone()));
    assert_eq!(
        f.drive.set_starred(&id, "req-1", ids.clone(), true).await,
        Ok(first.clone())
    );
    assert_eq!(f.spy.write_count(), 1);

    // Identical replay: zero new provider calls, identical results.
    assert_eq!(
        f.drive.set_starred(&id, "req-1", ids.clone(), true).await,
        Ok(first)
    );
    assert_eq!(f.spy.write_count(), 1);

    // Same requestId with a different target set or value is a conflict.
    assert_eq!(
        f.drive
            .set_starred(&id, "req-1", vec![eid("a")], true)
            .await,
        Err(RequestConflict)
    );
    assert_eq!(
        f.drive.set_starred(&id, "req-1", ids.clone(), false).await,
        Err(RequestConflict)
    );
    assert_eq!(f.spy.write_count(), 1);

    // A fresh requestId goes to the provider again.
    f.spy.queue_batch(Ok(vec![]));
    assert_eq!(
        f.drive.set_starred(&id, "req-2", ids, true).await,
        Ok(vec![])
    );
    assert_eq!(f.spy.write_count(), 2);

    // create_folder and rename_entry share the same requestId rules.
    f.spy.queue_create(Ok(FolderCreateOutcome::Created(entry(
        "new",
        EntryKind::Folder,
    ))));
    let created = f
        .drive
        .create_folder(&id, "req-3", None, "new".into())
        .await
        .unwrap();
    assert_eq!(f.spy.write_count(), 3);
    assert_eq!(
        f.drive
            .create_folder(&id, "req-3", None, "other".into())
            .await,
        Err(RequestConflict)
    );
    assert_eq!(
        f.drive
            .create_folder(&id, "req-3", None, "new".into())
            .await,
        Ok(created)
    );
    assert_eq!(f.spy.write_count(), 3);
}

#[tokio::test]
async fn batch_inputs_are_deduped_ordered_and_capped() {
    let f = Fixture::new();
    let id = f.login("A").await;

    let mut too_many = Vec::new();
    for n in 0..=128 {
        too_many.push(eid(&format!("e{n}")));
    }
    assert_eq!(
        f.drive.set_starred(&id, "r", too_many, true).await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.drive.set_starred(&id, "r", vec![eid(" ")], true).await,
        Err(InvalidInput)
    );
    assert_eq!(f.spy.write_count(), 0);

    f.spy.queue_batch(Ok(vec![]));
    let ids = vec![eid("a"), eid("b"), eid("a"), eid("c"), eid("b")];
    assert_eq!(f.drive.set_starred(&id, "r", ids, true).await, Ok(vec![]));
    assert_eq!(f.spy.batch_ids(), vec![vec!["a", "b", "c"]]);

    f.spy
        .set_detail("d", detail("d", "d", EntryKind::Folder, false, None));
    f.spy.queue_batch(Ok(vec![]));
    f.drive
        .move_entries(&id, "m", vec![eid("a"), eid("a")], Some(eid("d")))
        .await
        .unwrap();
    assert_eq!(f.spy.batch_ids()[1], vec!["a"]);
    f.spy.queue_batch(Ok(vec![]));
    f.drive
        .copy_entries(&id, "c", vec![eid("a"), eid("b")], Some(eid("")))
        .await
        .unwrap_err();
}

#[tokio::test]
async fn move_rejects_self_and_subtree_while_copy_allows_subtree() {
    let f = Fixture::new();
    let id = f.login("A").await;
    let ids = vec![eid("a")];
    f.spy.set_detail(
        "a",
        detail("a", "a.pdf", EntryKind::File, false, Some("root")),
    );
    f.spy.set_detail(
        "child",
        detail("child", "child", EntryKind::Folder, false, Some("a")),
    );
    f.spy.set_detail(
        "dest",
        detail("dest", "dest", EntryKind::Folder, false, Some("root")),
    );

    // Moving an entry into itself or into its own subtree is rejected before the provider.
    assert_eq!(
        f.drive
            .move_entries(&id, "r", ids.clone(), Some(eid("a")))
            .await,
        Err(MoveIntoSubtree)
    );
    assert_eq!(
        f.drive
            .move_entries(&id, "r", ids.clone(), Some(eid("child")))
            .await,
        Err(MoveIntoSubtree)
    );
    assert_eq!(f.spy.write_count(), 0);

    // Copying into a subtree is allowed.
    f.spy
        .queue_batch(Ok(vec![ok("a", "a.pdf", MutationOutcome::Succeeded)]));
    assert_eq!(
        f.drive
            .copy_entries(&id, "r", ids.clone(), Some(eid("child")))
            .await,
        Ok(vec![ok("a", "a.pdf", MutationOutcome::Succeeded)])
    );
    assert_eq!(f.spy.write_count(), 1);

    // Moving to a normal folder proceeds.
    f.spy.queue_batch(Ok(vec![]));
    assert_eq!(
        f.drive
            .move_entries(&id, "r2", ids.clone(), Some(eid("dest")))
            .await,
        Ok(vec![])
    );
    assert_eq!(f.spy.write_count(), 2);

    // An unknown move target surfaces the provider error without any write.
    assert_eq!(
        f.drive
            .move_entries(&id, "r3", ids.clone(), Some(eid("missing")))
            .await,
        Err(DriveNotFound)
    );
    assert_eq!(f.spy.write_count(), 2);
}

#[tokio::test]
async fn session_switch_during_provider_call_rejects_commit_without_recording() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy
        .set_detail("a", detail("a", "a.pdf", EntryKind::File, false, None));

    let (entered, release) = f.spy.arm_gate();
    f.spy
        .queue_batch(Ok(vec![ok("a", "a.pdf", MutationOutcome::Succeeded)]));
    let drive = f.drive.clone();
    let pending_id = id.clone();
    let ids = vec![eid("a")];
    let pending =
        tokio::spawn(async move { drive.set_starred(&pending_id, "req", ids, true).await });
    entered.await.unwrap();
    f.logout(&id).await;
    let b = f.login("B").await;
    release.send(()).unwrap();
    assert_eq!(pending.await.unwrap(), Err(SessionChanged));
    assert_eq!(f.spy.write_count(), 1);

    // No success record survived the aborted commit: the same requestId in the
    // new session must reach the provider again instead of replaying.
    f.spy.queue_batch(Ok(vec![]));
    assert_eq!(
        f.drive.set_starred(&b, "req", vec![eid("a")], true).await,
        Ok(vec![])
    );
    assert_eq!(f.spy.write_count(), 2);

    // The same fence guards create_folder.
    let (entered, release) = f.spy.arm_gate();
    f.spy.queue_create(Ok(FolderCreateOutcome::Created(entry(
        "new",
        EntryKind::Folder,
    ))));
    let drive = f.drive.clone();
    let pending_b = b.clone();
    let pending = tokio::spawn(async move {
        drive
            .create_folder(&pending_b, "req2", None, "new".into())
            .await
    });
    entered.await.unwrap();
    f.logout(&b).await;
    f.login("A").await;
    release.send(()).unwrap();
    assert_eq!(pending.await.unwrap(), Err(SessionChanged));
    assert_eq!(f.spy.write_count(), 3);
}

#[tokio::test]
async fn concurrent_identical_requests_replay_the_first_settlement() {
    let f = Fixture::new();
    let id = f.login("A").await;
    let (entered, release) = f.spy.arm_gate();
    f.spy.queue_create(Ok(FolderCreateOutcome::Created(entry(
        "new",
        EntryKind::Folder,
    ))));
    let drive = f.drive.clone();
    let pending_id = id.clone();
    let first = tokio::spawn(async move {
        drive
            .create_folder(&pending_id, "same", None, "new".into())
            .await
    });
    entered.await.unwrap();
    let second = f.drive.create_folder(&id, "same", None, "new".into());
    tokio::pin!(second);
    tokio::select! {
        biased;
        _ = &mut second => panic!("the second call must wait for the first settlement"),
        _ = std::future::ready(()) => {}
    }
    release.send(()).unwrap();
    assert_eq!(first.await.unwrap(), second.await);
    assert_eq!(f.spy.write_count(), 1);
    assert_eq!(
        f.drive
            .create_folder(&id, "same", Some(eid("-")), "new".into())
            .await,
        Err(RequestConflict)
    );
}

#[tokio::test]
async fn star_timeout_reconciles_to_resolved_or_unresolved() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy
        .set_detail("a", detail("a", "a.pdf", EntryKind::File, false, Some("x")));
    f.spy
        .set_detail("b", detail("b", "b.pdf", EntryKind::File, false, Some("x")));
    let ids = vec![eid("a"), eid("b")];
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive.set_starred(&id, "req", ids, true).await,
        Err(MutationUnknown)
    );
    let receipt = f.drive.pending_receipt(&id, "req").await.unwrap();
    assert_eq!(
        f.drive.pending_receipt(&id, "nope").await,
        Err(OperationNotFound)
    );

    // a reached the requested state, b did not.
    f.spy
        .set_detail("a", detail("a", "a.pdf", EntryKind::File, true, Some("x")));
    match f.drive.reconcile_mutation(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[1].outcome, MutationOutcome::Failed);
        }
        other => panic!("expected resolved star reconcile, got {other:?}"),
    }

    // An item that cannot be reobserved stays unknown and unresolved.
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive.set_starred(&id, "req2", vec![eid("c")], true).await,
        Err(MutationUnknown)
    );
    let receipt2 = f.drive.pending_receipt(&id, "req2").await.unwrap();
    match f.drive.reconcile_mutation(&id, &receipt2).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved star reconcile, got {other:?}"),
    }
}

#[tokio::test]
async fn move_timeout_reconciles_parents_and_final_names() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy
        .set_detail("a", detail("a", "a.pdf", EntryKind::File, false, Some("x")));
    f.spy
        .set_detail("b", detail("b", "b.pdf", EntryKind::File, false, Some("x")));
    f.spy.set_detail(
        "dest",
        detail("dest", "dest", EntryKind::Folder, false, None),
    );
    let ids = vec![eid("a"), eid("b")];
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .move_entries(&id, "mv", ids, Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt = f.drive.pending_receipt(&id, "mv").await.unwrap();

    // a landed in dest under a numbered name; b never left its original parent.
    f.spy.set_detail(
        "a",
        detail("a", "a(1).pdf", EntryKind::File, false, Some("dest")),
    );
    match f.drive.reconcile_mutation(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].entry_id, eid("a"));
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[0].final_name, Some("a(1).pdf".into()));
            assert_eq!(results[1].outcome, MutationOutcome::Failed);
            assert_eq!(results[1].final_name, None);
        }
        other => panic!("expected resolved move reconcile, got {other:?}"),
    }

    // An item whose fate cannot be determined stays unknown.
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .move_entries(&id, "mv2", vec![eid("c")], Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt2 = f.drive.pending_receipt(&id, "mv2").await.unwrap();
    match f.drive.reconcile_mutation(&id, &receipt2).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved move reconcile, got {other:?}"),
    }
}

#[tokio::test]
async fn copy_timeout_reconciles_target_candidates() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy
        .set_detail("a", detail("a", "a.pdf", EntryKind::File, false, Some("x")));
    f.spy.set_detail(
        "dest",
        detail("dest", "dest", EntryKind::Folder, false, None),
    );

    let existing = entry("a.pdf", EntryKind::File);
    // Only a newly observed candidate can settle the copy as successful.
    f.spy.queue_page(Ok(DrivePage {
        items: vec![existing.clone()],
        next_cursor: None,
    }));
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .copy_entries(&id, "cp", vec![eid("a")], Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt = f.drive.pending_receipt(&id, "cp").await.unwrap();
    f.spy.queue_page(Ok(DrivePage {
        items: vec![existing.clone(), entry("a(1).pdf", EntryKind::File)],
        next_cursor: None,
    }));
    match f.drive.reconcile_mutation(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[0].final_name, Some("a(1).pdf".into()));
        }
        other => panic!("expected resolved copy reconcile, got {other:?}"),
    }

    // The original candidate existed before the write: the copy failed.
    f.spy.queue_page(Ok(DrivePage {
        items: vec![existing.clone()],
        next_cursor: None,
    }));
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .copy_entries(&id, "cp2", vec![eid("a")], Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt2 = f.drive.pending_receipt(&id, "cp2").await.unwrap();
    f.spy.queue_page(Ok(DrivePage {
        items: vec![existing],
        next_cursor: None,
    }));
    match f.drive.reconcile_mutation(&id, &receipt2).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Failed);
        }
        other => panic!("expected resolved copy-failure reconcile, got {other:?}"),
    }

    // The source vanished: unknown and unresolved.
    f.spy.queue_page(Ok(DrivePage {
        items: vec![],
        next_cursor: None,
    }));
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .copy_entries(&id, "cp3", vec![eid("a")], Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt3 = f.drive.pending_receipt(&id, "cp3").await.unwrap();
    f.spy.remove_detail("a");
    f.spy.queue_page(Ok(DrivePage {
        items: vec![],
        next_cursor: None,
    }));
    match f.drive.reconcile_mutation(&id, &receipt3).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved copy reconcile, got {other:?}"),
    }
}

#[tokio::test]
async fn create_and_rename_timeout_reconcile_paths() {
    let f = Fixture::new();
    let id = f.login("A").await;

    f.spy.queue_create(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .create_folder(&id, "cr", None, "新文件夹".into())
            .await,
        Err(MutationUnknown)
    );
    let receipt = f.drive.pending_receipt(&id, "cr").await.unwrap();
    f.spy.queue_page(Ok(DrivePage {
        items: vec![DriveEntry {
            id: eid("new-1"),
            ..entry("新文件夹", EntryKind::Folder)
        }],
        next_cursor: None,
    }));
    match f.drive.reconcile_mutation(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].entry_id, eid("new-1"));
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[0].final_name, Some("新文件夹".into()));
        }
        other => panic!("expected resolved create reconcile, got {other:?}"),
    }

    // A folder that never appeared stays unresolved with no item records.
    f.spy.queue_create(Err(MutationUnknown));
    assert_eq!(
        f.drive.create_folder(&id, "cr2", None, "缺失".into()).await,
        Err(MutationUnknown)
    );
    let receipt2 = f.drive.pending_receipt(&id, "cr2").await.unwrap();
    f.spy.queue_page(Ok(DrivePage {
        items: vec![],
        next_cursor: None,
    }));
    match f.drive.reconcile_mutation(&id, &receipt2).await {
        Ok(ReconcileOutcome::Unresolved { results }) => assert!(results.is_empty()),
        other => panic!("expected unresolved create reconcile, got {other:?}"),
    }

    f.spy.set_detail(
        "a",
        detail("a", "renamed.pdf", EntryKind::File, false, Some("x")),
    );
    f.spy.queue_rename(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .rename_entry(&id, "rn", eid("a"), "renamed.pdf".into())
            .await,
        Err(MutationUnknown)
    );
    let receipt3 = f.drive.pending_receipt(&id, "rn").await.unwrap();
    match f.drive.reconcile_mutation(&id, &receipt3).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].entry_id, eid("a"));
            assert_eq!(results[0].name, "renamed.pdf");
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
        }
        other => panic!("expected resolved rename reconcile, got {other:?}"),
    }

    // The stored name still differs from the requested one: unresolved.
    f.spy.queue_rename(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .rename_entry(&id, "rn2", eid("a"), "never.pdf".into())
            .await,
        Err(MutationUnknown)
    );
    let receipt4 = f.drive.pending_receipt(&id, "rn2").await.unwrap();
    match f.drive.reconcile_mutation(&id, &receipt4).await {
        Ok(ReconcileOutcome::Unresolved { results }) => assert!(results.is_empty()),
        other => panic!("expected unresolved rename reconcile, got {other:?}"),
    }
}

#[tokio::test]
async fn reconcile_rejects_missing_and_foreign_receipts() {
    let f = Fixture::new();
    let id = f.login("A").await;

    assert_eq!(
        f.drive
            .reconcile_mutation(&id, &MutationReceiptId("malformed".into()))
            .await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.drive
            .reconcile_mutation(&id, &MutationReceiptId("x:not-a-number".into()))
            .await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.drive
            .reconcile_mutation(&id, &MutationReceiptId("foreign:1".into()))
            .await,
        Err(OperationNotFound)
    );
    // The receipt format binds to the issuing session.
    assert_eq!(
        f.drive
            .reconcile_mutation(&id, &MutationReceiptId(format!("{id}:99")))
            .await,
        Err(OperationNotFound)
    );
    // Reconciling while nobody is logged in is a session error, not a lookup miss.
    f.logout(&id).await;
    assert_eq!(
        f.drive
            .reconcile_mutation(&id, &MutationReceiptId(format!("{id}:1")))
            .await,
        Err(SessionChanged)
    );
}

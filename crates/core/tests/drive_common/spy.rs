use super::*;
#[derive(Default)]
pub struct Identity {
    pub account: Mutex<String>,
}

impl Identity {
    pub fn credentials(&self) -> StoredCredential {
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

pub type Gate = (oneshot::Sender<()>, oneshot::Receiver<()>);

#[derive(Default)]
pub struct Spy {
    calls: Mutex<Vec<&'static str>>,
    batch_ids: Mutex<Vec<Vec<String>>>,
    creates: Mutex<VecDeque<Result<FolderCreateOutcome, DomainError>>>,
    renames: Mutex<VecDeque<Result<RenameOutcome, DomainError>>>,
    batches: Mutex<VecDeque<Result<Vec<BatchItemResult>, DomainError>>>,
    details: Mutex<HashMap<String, DriveEntryDetail>>,
    get_errors: Mutex<VecDeque<DomainError>>,
    local_ancestors: Mutex<HashMap<String, Vec<EntryId>>>,
    pages: Mutex<VecDeque<Result<DrivePage, DomainError>>>,
    gate: Mutex<Option<Gate>>,
}

impl Spy {
    pub fn queue_create(&self, result: Result<FolderCreateOutcome, DomainError>) {
        self.creates.lock().unwrap().push_back(result);
    }

    pub fn queue_rename(&self, result: Result<RenameOutcome, DomainError>) {
        self.renames.lock().unwrap().push_back(result);
    }

    pub fn queue_batch(&self, result: Result<Vec<BatchItemResult>, DomainError>) {
        self.batches.lock().unwrap().push_back(result);
    }

    pub fn queue_page(&self, result: Result<DrivePage, DomainError>) {
        self.pages.lock().unwrap().push_back(result);
    }

    pub fn set_detail(&self, id: &str, detail: DriveEntryDetail) {
        self.details.lock().unwrap().insert(id.into(), detail);
    }

    pub fn queue_get_error(&self, error: DomainError) {
        self.get_errors.lock().unwrap().push_back(error);
    }

    pub fn remove_detail(&self, id: &str) {
        self.details.lock().unwrap().remove(id);
    }

    /// LC-6: what the local index knows about the folders above `id`.
    pub fn set_local_ancestors(&self, id: &str, ancestors: &[&str]) {
        self.local_ancestors
            .lock()
            .unwrap()
            .insert(id.into(), ancestors.iter().map(|id| eid(id)).collect());
    }

    /// Every provider call in order, reads included.
    pub fn provider_calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }

    pub fn arm_gate(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered, observed) = oneshot::channel();
        let (release, resumed) = oneshot::channel();
        *self.gate.lock().unwrap() = Some((entered, resumed));
        (observed, release)
    }

    pub fn batch_ids(&self) -> Vec<Vec<String>> {
        self.batch_ids.lock().unwrap().clone()
    }

    pub fn write_count(&self) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| matches!(**call, "create" | "rename" | "star" | "move" | "copy"))
            .count()
    }

    pub async fn enter_gate(&self) {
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
            if let Some(error) = self.get_errors.lock().unwrap().pop_front() {
                return Err(error);
            }
            self.details
                .lock()
                .unwrap()
                .get(&id.0)
                .cloned()
                .ok_or(DriveNotFound)
        })
    }
    fn entry_head<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryHead> {
        Box::pin(async move {
            self.calls.lock().unwrap().push("head");
            let detail = self
                .details
                .lock()
                .unwrap()
                .get(&id.0)
                .cloned()
                .ok_or(DriveNotFound)?;
            Ok(DriveEntryHead {
                id: detail.entry.id,
                parent_id: detail
                    .location_path
                    .last()
                    .and_then(|ancestor| ancestor.id.clone()),
                name: detail.entry.name,
                kind: detail.entry.kind,
            })
        })
    }
    fn local_ancestors<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, Option<Vec<EntryId>>> {
        Box::pin(async move { Ok(self.local_ancestors.lock().unwrap().get(&id.0).cloned()) })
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

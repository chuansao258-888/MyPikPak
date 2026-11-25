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

#[derive(Default)]
pub struct DriveSpy {
    pub details: Mutex<HashMap<String, DriveEntryDetail>>,
    pub pages: Mutex<VecDeque<Result<DrivePage, DomainError>>>,
}

impl DriveSpy {
    pub fn set_detail(&self, id: &str, detail: DriveEntryDetail) {
        self.details.lock().unwrap().insert(id.into(), detail);
    }

    pub fn queue_page(&self, result: Result<DrivePage, DomainError>) {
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
pub struct TrashSpy {
    pub calls: Mutex<Vec<&'static str>>,
    pub remove_ids: Mutex<Vec<Vec<String>>>,
    pub purge_ids: Mutex<Vec<Vec<String>>>,
    pub pages: Mutex<VecDeque<Result<TrashPage, DomainError>>>,
    pub removes: Mutex<VecDeque<Result<Vec<BatchItemResult>, DomainError>>>,
    pub restores: Mutex<VecDeque<Result<RestoreOutcome, DomainError>>>,
    pub purges: Mutex<VecDeque<Result<Vec<BatchItemResult>, DomainError>>>,
    pub empties: Mutex<VecDeque<Result<EmptyOutcome, DomainError>>>,
}

impl TrashSpy {
    pub fn queue_page(&self, result: Result<TrashPage, DomainError>) {
        self.pages.lock().unwrap().push_back(result);
    }
    pub fn queue_remove(&self, result: Result<Vec<BatchItemResult>, DomainError>) {
        self.removes.lock().unwrap().push_back(result);
    }
    pub fn queue_restore(&self, result: Result<RestoreOutcome, DomainError>) {
        self.restores.lock().unwrap().push_back(result);
    }
    pub fn queue_purge(&self, result: Result<Vec<BatchItemResult>, DomainError>) {
        self.purges.lock().unwrap().push_back(result);
    }
    pub fn queue_empty(&self, result: Result<EmptyOutcome, DomainError>) {
        self.empties.lock().unwrap().push_back(result);
    }
    pub fn remove_ids(&self) -> Vec<Vec<String>> {
        self.remove_ids.lock().unwrap().clone()
    }
    pub fn purge_ids(&self) -> Vec<Vec<String>> {
        self.purge_ids.lock().unwrap().clone()
    }
    pub fn call_count(&self, kind: &str) -> usize {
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
                    deleted_total_count: Some(0),
                }))
        })
    }
}

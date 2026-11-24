use super::*;

pub struct Pause {
    pub entered: oneshot::Receiver<()>,
    pub release: oneshot::Sender<()>,
}

pub type Gate = (oneshot::Sender<()>, oneshot::Receiver<()>);

#[derive(Default)]
pub struct Data {
    pub calls: Vec<Step>,
    pub pauses: HashMap<Step, Gate>,
    pub faults: HashMap<Step, DomainError>,
    pub stored: Option<StoredCredential>,
    pub marker: Option<AccountScope>,
    pub next_account: &'static str,
}

#[derive(Clone, Default)]
pub struct Fixture(pub Arc<Mutex<Data>>);

impl Fixture {
    pub fn build(&self, instance: &str) -> Arc<SessionService> {
        let capability = Arc::new(
            CapabilityService::new(CATALOG, &[(LOGIN_OPERATION, AdapterKind::Fake)]).unwrap(),
        );
        Arc::new(SessionService::new(
            instance.into(),
            capability,
            Some(Arc::new(self.clone())),
            Arc::new(self.clone()),
        ))
    }

    pub fn calls(&self, step: Step) -> usize {
        self.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|&&call| call == step)
            .count()
    }

    pub fn pause(&self, step: Step) -> Pause {
        let (entered_signal, entered) = oneshot::channel();
        let (release, resume) = oneshot::channel();
        self.0
            .lock()
            .unwrap()
            .pauses
            .insert(step, (entered_signal, resume));
        Pause { entered, release }
    }

    pub fn fail(&self, step: Step, error: DomainError) {
        self.0.lock().unwrap().faults.insert(step, error);
    }

    pub async fn step(&self, step: Step) -> Result<(), DomainError> {
        let (gate, error) = {
            let mut data = self.0.lock().unwrap();
            data.calls.push(step);
            (data.pauses.remove(&step), data.faults.remove(&step))
        };
        if let Some((entered, resume)) = gate {
            entered.send(()).unwrap();
            resume.await.unwrap();
        }
        error.map_or(Ok(()), Err)
    }

    pub fn stored_account(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap()
            .stored
            .as_ref()
            .map(|credential| credential.account_scope.clone())
    }
}

pub fn credential(account: &str) -> StoredCredential {
    StoredCredential {
        account_scope: account.into(),
        account_label: account.into(),
        access_token: "test-access-secret".into(),
        refresh_token: "test-refresh-secret".into(),
    }
}

impl AuthRemote for Fixture {
    fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        Box::pin(async move {
            self.step(Step::Launch).await?;
            let fake = self.clone();
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async move {
                    fake.step(Step::Browser).await.unwrap();
                }),
            })
        })
    }

    fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, StoredCredential> {
        Box::pin(async move {
            let value = credential(self.0.lock().unwrap().next_account);
            self.step(Step::Verify).await?;
            Ok(value)
        })
    }

    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn refresh_tokens<'a>(
        &'a self,
        account: &'a AccountScope,
        _: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        Box::pin(async move {
            self.step(Step::Refresh).await?;
            Ok(credential(account))
        })
    }

    fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

impl CredentialStore for Fixture {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        Box::pin(async {
            self.step(Step::Load).await?;
            Ok(self.0.lock().unwrap().stored.clone())
        })
    }

    fn save<'a>(&'a self, value: &'a StoredCredential) -> PortResult<'a, ()> {
        Box::pin(async move {
            self.step(Step::Save).await?;
            self.0.lock().unwrap().stored = Some(value.clone());
            Ok(())
        })
    }

    fn clear(&self) -> PortResult<'_, ()> {
        Box::pin(async {
            self.step(Step::Clear).await?;
            self.0.lock().unwrap().stored = None;
            Ok(())
        })
    }

    fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
        Box::pin(async {
            self.step(Step::ReadMarker).await?;
            Ok(self.0.lock().unwrap().marker.clone())
        })
    }

    fn write_revocation<'a>(&'a self, account: &'a AccountScope) -> PortResult<'a, ()> {
        Box::pin(async move {
            self.step(Step::WriteMarker).await?;
            self.0.lock().unwrap().marker = Some(account.clone());
            Ok(())
        })
    }

    fn remove_revocation(&self) -> PortResult<'_, ()> {
        Box::pin(async {
            self.step(Step::RemoveMarker).await?;
            self.0.lock().unwrap().marker = None;
            Ok(())
        })
    }
}

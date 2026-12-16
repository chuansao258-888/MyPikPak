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
    /// (interval_secs, expires_in_secs) for the device ticket; default 2/20.
    pub device_ticket: Option<(u64, u64)>,
    pub device_polls: VecDeque<Result<DeviceLoginPoll, DomainError>>,
    pub device_poll_at: Vec<u64>,
    pub device_start: Option<tokio::time::Instant>,
    pub refresh_at: Vec<u64>,
    pub refresh_start: Option<tokio::time::Instant>,
    pub repeat_faults: HashMap<Step, DomainError>,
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

    pub fn fail_always(&self, step: Step, error: DomainError) {
        self.0.lock().unwrap().repeat_faults.insert(step, error);
    }

    pub fn mark_refresh_start(&self) {
        self.0.lock().unwrap().refresh_start = Some(tokio::time::Instant::now());
    }

    pub fn refresh_poll_at_ms(&self) -> Vec<u64> {
        self.0.lock().unwrap().refresh_at.clone()
    }

    pub async fn step(&self, step: Step) -> Result<(), DomainError> {
        let (gate, error) = {
            let mut data = self.0.lock().unwrap();
            data.calls.push(step);
            let error = data
                .faults
                .remove(&step)
                .or_else(|| data.repeat_faults.get(&step).copied());
            (data.pauses.remove(&step), error)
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

    pub fn script_device(
        &self,
        interval_secs: u64,
        expires_in_secs: u64,
        polls: Vec<Result<DeviceLoginPoll, DomainError>>,
    ) {
        let mut data = self.0.lock().unwrap();
        data.device_ticket = Some((interval_secs, expires_in_secs));
        data.device_polls = polls.into();
        data.device_start = Some(tokio::time::Instant::now());
    }

    /// Virtual seconds (tokio clock) at each `poll_device_login` entry.
    pub fn device_poll_at(&self) -> Vec<u64> {
        self.0.lock().unwrap().device_poll_at.clone()
    }

    /// The ordered credential-store mutations of the whole run.
    pub fn store_calls(&self) -> Vec<Step> {
        self.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .copied()
            .filter(|step| matches!(step, Step::Clear | Step::Save))
            .collect()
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

    fn sign_in_password<'a>(
        &'a self,
        _username: &'a str,
        _password: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        Box::pin(async move {
            let value = credential(self.0.lock().unwrap().next_account);
            self.step(Step::Password).await?;
            Ok(value)
        })
    }

    fn send_phone_code<'a>(&'a self, _: &'a AttemptId, _: &'a str) -> PortResult<'a, ()> {
        Box::pin(async move { self.step(Step::PhoneSend).await })
    }

    fn sign_in_phone_code<'a>(
        &'a self,
        _: &'a AttemptId,
        _: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        Box::pin(async move {
            let value = credential(self.0.lock().unwrap().next_account);
            self.step(Step::PhoneCode).await?;
            Ok(value)
        })
    }

    fn begin_device_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, DeviceLoginTicket> {
        Box::pin(async move {
            self.step(Step::DeviceBegin).await?;
            let (interval_secs, expires_in_secs) =
                self.0.lock().unwrap().device_ticket.unwrap_or((2, 20));
            Ok(DeviceLoginTicket {
                url: "https://device.example.invalid/qr".into(),
                interval_secs,
                expires_in_secs,
            })
        })
    }

    fn poll_device_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, DeviceLoginPoll> {
        Box::pin(async move {
            self.step(Step::DevicePoll).await?;
            let mut data = self.0.lock().unwrap();
            let start = data.device_start.expect("script_device called first");
            data.device_poll_at.push(
                tokio::time::Instant::now()
                    .saturating_duration_since(start)
                    .as_secs(),
            );
            match data.device_polls.pop_front() {
                Some(poll) => poll,
                None => Err(DomainError::UnsupportedCapability),
            }
        })
    }

    fn refresh_tokens<'a>(
        &'a self,
        account: &'a AccountScope,
        _: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        Box::pin(async move {
            {
                let mut data = self.0.lock().unwrap();
                if let Some(start) = data.refresh_start {
                    data.refresh_at.push(
                        tokio::time::Instant::now()
                            .saturating_duration_since(start)
                            .as_millis() as u64,
                    );
                }
            }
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

use super::*;

pub struct Fixture {
    pub identity: Arc<Identity>,
    pub session: Arc<SessionService>,
    pub trash: Arc<TrashService>,
    pub spy: Arc<TrashSpy>,
    pub drive_spy: Arc<DriveSpy>,
}

impl Fixture {
    pub fn new(trash_enabled: bool) -> Self {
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
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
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

    pub async fn login(&self, account: &str) -> String {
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

    pub async fn logout(&self, id: &str) {
        self.session
            .logout(LogoutInput {
                expected_session_id: Some(id.into()),
                ..Default::default()
            })
            .await
            .unwrap();
    }
}

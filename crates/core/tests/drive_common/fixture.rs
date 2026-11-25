use super::*;
pub struct Fixture {
    pub identity: Arc<Identity>,
    pub session: Arc<SessionService>,
    pub drive: Arc<DriveService>,
    pub spy: Arc<Spy>,
}

impl Fixture {
    pub fn new() -> Self {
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
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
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

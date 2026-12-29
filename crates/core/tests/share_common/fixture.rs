use super::*;

pub struct FixedShareClock;

impl ShareClock for FixedShareClock {
    fn today_local(&self) -> CalendarDate {
        CalendarDate::new(2026, 11, 27)
    }
}

pub struct Fixture {
    pub session: Arc<SessionService>,
    pub share: Arc<ShareService>,
    pub identity: Arc<Identity>,
    pub probe: Arc<Probe>,
}
impl Fixture {
    pub fn new() -> Self {
        let mut wired = vec![
            (LOGIN_OPERATION, AdapterKind::Fake),
            (LIST_OPERATION, AdapterKind::Fake),
            (GET_OPERATION, AdapterKind::Fake),
            (MOVE_OPERATION, AdapterKind::Fake),
        ];
        wired.extend(SHARE_OPERATIONS.map(|operation| (operation, AdapterKind::Fake)));
        let caps = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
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
            Arc::new(FixedShareClock),
        ));
        Self {
            session,
            share,
            identity,
            probe,
        }
    }

    pub async fn login(&self, scope: &str) -> String {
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

    pub async fn logout(&self, id: &str) {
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

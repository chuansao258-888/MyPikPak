use std::sync::Arc;

use super::*;

use super::transfer_common::Fixture;

pub struct CloudFixture {
    fixture: Fixture,
    pub sid: String,
    pub account: String,
    pub ledger: Option<Arc<MemoryLedger>>,
    pub peer: Arc<CloudPeer>,
    pub clock: Arc<TestClock>,
    pub service: Arc<CloudService>,
}

impl CloudFixture {
    pub async fn new() -> Self {
        Self::build(true, true, true, TestClock::manual()).await
    }

    pub async fn build(cloud: bool, archive: bool, ledger: bool, clock: Arc<TestClock>) -> Self {
        let fixture = Fixture::build(false, false, clock.clone(), 0);
        let account = "synthetic-a".to_string();
        let sid = fixture.login(&account).await;
        let mut wired = vec![(LOGIN_OPERATION, AdapterKind::Fake)];
        if cloud {
            wired.extend([
                (CLOUD_CREATE_OPERATION, AdapterKind::Fake),
                (CLOUD_LIST_OPERATION, AdapterKind::Fake),
                (CLOUD_STATUS_OPERATION, AdapterKind::Fake),
                (CLOUD_REMOVE_OPERATION, AdapterKind::Fake),
                (TAR_CREATE_OPERATION, AdapterKind::Fake),
                (TAR_UNPACK_OPERATION, AdapterKind::Fake),
                (TAR_STATUS_OPERATION, AdapterKind::Fake),
            ]);
        }
        if archive {
            wired.extend([
                (ARCHIVE_LIST_OPERATION, AdapterKind::Fake),
                (ARCHIVE_EXTRACT_OPERATION, AdapterKind::Fake),
                (ARCHIVE_STATUS_OPERATION, AdapterKind::Fake),
            ]);
        }
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
                &wired,
            )
            .unwrap(),
        );
        let peer = Arc::new(CloudPeer::default());
        let ledger = ledger.then(|| Arc::new(MemoryLedger::default()));
        let service = CloudService::new(
            capability,
            fixture.session.clone(),
            cloud.then(|| peer.clone() as Arc<dyn CloudRemote>),
            archive.then(|| peer.clone() as Arc<dyn ArchiveRemote>),
            ledger
                .clone()
                .map(|ledger| ledger as Arc<dyn SubmissionLedgerStore>),
            clock.clone(),
        );
        Self {
            fixture,
            sid,
            account,
            ledger,
            peer,
            clock,
            service,
        }
    }

    pub fn ledger(&self) -> &Arc<MemoryLedger> {
        self.ledger.as_ref().expect("ledger enabled")
    }

    pub async fn logout(&self) {
        self.fixture.logout(&self.sid).await;
    }

    pub async fn login_as(&self, account: &str) -> String {
        self.fixture.login(account).await
    }

    pub fn row(&self, operation: &str) -> Option<Submission> {
        self.ledger().row(&self.account, operation)
    }

    pub async fn create(
        &self,
        input: CloudCreateInput,
    ) -> Result<Vec<mypikpak_domain::cloud::CloudAdmission>, DomainError> {
        self.service.create_tasks(&self.sid, input).await
    }

    pub async fn subscribe(&self) -> CloudSubscription {
        self.service.subscribe(&self.sid).await.unwrap()
    }

    pub fn client_password(value: &str) -> SecretPassword {
        SecretPassword::new(value.into())
    }
}

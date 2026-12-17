//! CloudService composition root: dependencies, fences and ledger plumbing.

use std::sync::{Arc, Mutex};

use mypikpak_domain::{error::DomainError, session::AccountScope};
use tokio::sync::Mutex as AsyncMutex;

use crate::{
    capability::CapabilityService,
    ledger::{Submission, SubmissionStatus, ports::SubmissionLedgerStore},
    session::SessionService,
};

use crate::cloud::{
    ports::{ArchiveRemote, CloudClock, CloudRemote},
    runtime::Inner,
    views::CLOUD_RESOURCE_STATUS_OPERATION,
};

pub struct CloudService {
    pub(in crate::cloud) capability: Arc<CapabilityService>,
    pub(in crate::cloud) session: Arc<SessionService>,
    pub(in crate::cloud) cloud: Option<Arc<dyn CloudRemote>>,
    pub(in crate::cloud) archive: Option<Arc<dyn ArchiveRemote>>,
    pub(in crate::cloud) ledger: Option<Arc<dyn SubmissionLedgerStore>>,
    pub(in crate::cloud) clock: Arc<dyn CloudClock>,
    pub(in crate::cloud) inner: Mutex<Inner>,
    pub(in crate::cloud) refresh_lock: AsyncMutex<()>,
    pub(in crate::cloud) tar_commit_lock: AsyncMutex<()>,
    pub(in crate::cloud) extract_lock: AsyncMutex<()>,
    pub(in crate::cloud) tasks: crate::shared::tasks::TaskRegistry,
}

impl CloudService {
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        cloud: Option<Arc<dyn CloudRemote>>,
        archive: Option<Arc<dyn ArchiveRemote>>,
        ledger: Option<Arc<dyn SubmissionLedgerStore>>,
        clock: Arc<dyn CloudClock>,
    ) -> Arc<Self> {
        Arc::new(Self {
            capability,
            session,
            cloud,
            archive,
            ledger,
            clock,
            inner: Mutex::new(Inner::default()),
            refresh_lock: AsyncMutex::new(()),
            tar_commit_lock: AsyncMutex::new(()),
            extract_lock: AsyncMutex::new(()),
            tasks: crate::shared::tasks::TaskRegistry::default(),
        })
    }

    pub(in crate::cloud) fn account(
        &self,
        expected: &str,
        epoch: u64,
    ) -> Result<AccountScope, DomainError> {
        self.session
            .with_committed_account(expected, Some(epoch), |_, scope| Ok(scope.clone()))
    }

    pub(in crate::cloud) fn fence(&self, expected: &str, epoch: u64) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))
    }

    pub(in crate::cloud) fn require_cloud(
        &self,
        expected: &str,
        operation: &str,
    ) -> Result<u64, DomainError> {
        let epoch = self
            .session
            .with_committed_account(expected, None, |epoch, _| Ok(epoch))?;
        if self.cloud.is_none() {
            return Err(DomainError::UnsupportedCapability);
        }
        self.capability.require_enabled(operation)?;
        Ok(epoch)
    }

    pub(in crate::cloud) fn require_archive(
        &self,
        expected: &str,
        operation: &str,
    ) -> Result<u64, DomainError> {
        let epoch = self
            .session
            .with_committed_account(expected, None, |epoch, _| Ok(epoch))?;
        if self.archive.is_none() {
            return Err(DomainError::UnsupportedCapability);
        }
        self.capability.require_enabled(operation)?;
        Ok(epoch)
    }

    pub(in crate::cloud) fn cloud_remote(&self) -> Result<Arc<dyn CloudRemote>, DomainError> {
        self.cloud.clone().ok_or(DomainError::UnsupportedCapability)
    }

    pub(in crate::cloud) fn archive_remote(&self) -> Result<Arc<dyn ArchiveRemote>, DomainError> {
        self.archive
            .clone()
            .ok_or(DomainError::UnsupportedCapability)
    }

    pub(in crate::cloud) fn ledger(&self) -> Result<Arc<dyn SubmissionLedgerStore>, DomainError> {
        self.ledger
            .clone()
            .ok_or(DomainError::UnsupportedCapability)
    }

    /// CLD-09 (R4/R6): pre-submit resource verdict. A provider failure is a
    /// dependency failure the caller treats as `Other`; it never blocks.
    pub async fn resource_status(
        &self,
        expected: &str,
        link: &str,
    ) -> Result<crate::cloud::ports::ResourceStatus, DomainError> {
        if link.trim().is_empty() || link.len() > 2048 {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_cloud(expected, CLOUD_RESOURCE_STATUS_OPERATION)?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        let status = remote.resource_status(&account, link).await?;
        self.fence(expected, epoch)?;
        Ok(status)
    }

    pub(in crate::cloud) async fn ledger_call<T: Send + 'static>(
        ledger: &Arc<dyn SubmissionLedgerStore>,
        job: impl FnOnce(&dyn SubmissionLedgerStore) -> Result<T, DomainError> + Send + 'static,
    ) -> Result<T, DomainError> {
        let ledger = ledger.clone();
        crate::tasks::spawn_blocking(move || job(ledger.as_ref()))
            .await
            .map_err(|_| DomainError::StorageFailed)?
    }

    pub fn observe_terminal(
        &self,
    ) -> (
        Vec<mypikpak_domain::settings::TerminalEvent>,
        tokio::sync::mpsc::UnboundedReceiver<mypikpak_domain::settings::TerminalEvent>,
    ) {
        let mut inner = crate::shared::sync::lock(&self.inner);
        let baseline: Vec<_> = inner.terminal_baseline.iter().cloned().collect();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        inner.terminal_subscribers.push(tx);
        (baseline, rx)
    }

    pub(in crate::cloud) async fn commit_row(
        &self,
        ledger: &Arc<dyn SubmissionLedgerStore>,
        row: Submission,
        previous: SubmissionStatus,
        attempt: u64,
    ) -> Result<(), DomainError> {
        let updated = Self::ledger_call(ledger, move |store| {
            store.update_operation(&row, previous, attempt)
        })
        .await?;
        if updated {
            Ok(())
        } else {
            Err(DomainError::OutcomeUnknown)
        }
    }
}

use mypikpak_domain::{drive::LocalPin, error::DomainError};
use std::sync::Arc;

use crate::session::SessionService;

pub const DEFAULT_LOCAL_PIN_NAMES: [&str; 2] = ["Pack From Shared", "My Pack"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefaultPins {
    pub changed: bool,
    pub pending: bool,
}

pub trait LocalPinStore: Send + Sync {
    fn list(&self, account: &str) -> Result<Vec<LocalPin>, DomainError>;
    fn apply_defaults(&self, account: &str) -> Result<DefaultPins, DomainError>;
    fn pin(&self, account: &str, pin: &LocalPin) -> Result<(), DomainError>;
    fn unpin(&self, account: &str, entry_id: &str) -> Result<(), DomainError>;
    fn rename(&self, account: &str, entry_id: &str, name: &str) -> Result<(), DomainError>;
    fn move_to(
        &self,
        account: &str,
        entry_id: &str,
        parent_id: Option<&str>,
    ) -> Result<(), DomainError>;
}

pub struct LocalPinService {
    session: Arc<SessionService>,
    store: Arc<dyn LocalPinStore>,
}

impl LocalPinService {
    pub fn new(session: Arc<SessionService>, store: Arc<dyn LocalPinStore>) -> Self {
        Self { session, store }
    }

    pub fn list(&self, expected_session_id: &str) -> Result<Vec<LocalPin>, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self.store.list(&account)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }

    pub fn apply_defaults(&self, expected_session_id: &str) -> Result<DefaultPins, DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        let result = self.store.apply_defaults(&account)?;
        self.refence(expected_session_id, epoch, &account)?;
        Ok(result)
    }

    pub fn pin(&self, expected_session_id: &str, pin: &LocalPin) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        self.store.pin(&account, pin)?;
        self.refence(expected_session_id, epoch, &account)
    }

    pub fn unpin(&self, expected_session_id: &str, entry_id: &str) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(expected_session_id)?;
        self.store.unpin(&account, entry_id)?;
        self.refence(expected_session_id, epoch, &account)
    }
    pub fn rename(&self, session: &str, entry_id: &str, name: &str) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(session)?;
        self.store.rename(&account, entry_id, name)?;
        self.refence(session, epoch, &account)
    }

    pub fn move_to(
        &self,
        session: &str,
        entry_id: &str,
        parent_id: Option<&str>,
    ) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(session)?;
        self.store.move_to(&account, entry_id, parent_id)?;
        self.refence(session, epoch, &account)
    }

    fn account_epoch(&self, session: &str) -> Result<(u64, String), DomainError> {
        self.session
            .with_committed_account(session, None, |epoch, account| {
                Ok((epoch, account.to_string()))
            })
    }

    fn refence(&self, session: &str, epoch: u64, account: &str) -> Result<(), DomainError> {
        self.session
            .with_committed_account(session, Some(epoch), |_, current| {
                if current == account {
                    Ok(())
                } else {
                    Err(DomainError::SessionChanged)
                }
            })
    }
}

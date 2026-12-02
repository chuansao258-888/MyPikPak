use mypikpak_domain::{drive::LocalPin, error::DomainError};
use std::sync::Arc;

use crate::session::SessionService;

pub trait LocalPinStore: Send + Sync {
    fn list(&self, account: &str) -> Result<Vec<LocalPin>, DomainError>;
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
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.list(account)
            })
    }

    pub fn pin(&self, expected_session_id: &str, pin: &LocalPin) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.pin(account, pin)
            })
    }

    pub fn unpin(&self, expected_session_id: &str, entry_id: &str) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |_, account| {
                self.store.unpin(account, entry_id)
            })
    }
    pub fn rename(&self, session: &str, entry_id: &str, name: &str) -> Result<(), DomainError> {
        self.session
            .with_committed_account(session, None, |_, account| {
                self.store.rename(account, entry_id, name)
            })
    }

    pub fn move_to(
        &self,
        session: &str,
        entry_id: &str,
        parent_id: Option<&str>,
    ) -> Result<(), DomainError> {
        self.session
            .with_committed_account(session, None, |_, account| {
                self.store.move_to(account, entry_id, parent_id)
            })
    }
}

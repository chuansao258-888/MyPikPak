//! Shared session-scoped write-ledger replay and settle template for drive
//! and trash (CA-1).

use std::sync::Mutex;

use mypikpak_domain::{drive::MutationReceiptId, error::DomainError, session::AccountScope};

use crate::session::SessionService;

pub(crate) trait ReplayEntry {
    type Outcome: Clone;

    fn digest(&self) -> &str;

    fn outcome(&self) -> &Self::Outcome;
}

pub(crate) trait SessionLedger {
    type Entry: ReplayEntry;

    fn select_session(&mut self, session_id: &str);

    fn fresh_receipt(&mut self) -> Result<MutationReceiptId, DomainError>;

    fn lookup(&self, key: &str) -> Option<&Self::Entry>;
}

pub(crate) type ReplayOutcome<T> = (u64, AccountScope, Option<T>);

pub(crate) fn replay<L: SessionLedger>(
    session: &SessionService,
    expected_session_id: &str,
    ledger: &Mutex<L>,
    request_id: &str,
    digest: &str,
) -> Result<ReplayOutcome<<L::Entry as ReplayEntry>::Outcome>, DomainError> {
    session.with_committed_account(expected_session_id, None, |epoch, account| {
        let mut ledger = crate::shared::sync::lock(ledger);
        ledger.select_session(expected_session_id);
        let replay = match ledger.lookup(request_id) {
            Some(entry) if entry.digest() != digest => {
                return Err(DomainError::RequestConflict);
            }
            Some(entry) => Some(entry.outcome().clone()),
            None => None,
        };
        Ok((epoch, account.clone(), replay))
    })
}

pub(crate) fn settle_in_session<L, T>(
    session: &SessionService,
    expected_session_id: &str,
    epoch: u64,
    ledger: &Mutex<L>,
    write: impl FnOnce(&mut L, MutationReceiptId) -> Result<T, DomainError>,
) -> Result<T, DomainError>
where
    L: SessionLedger,
{
    session.with_committed_account(expected_session_id, Some(epoch), |_, _| {
        let mut ledger = crate::shared::sync::lock(ledger);
        ledger.select_session(expected_session_id);
        let receipt = ledger.fresh_receipt()?;
        write(&mut ledger, receipt)
    })
}

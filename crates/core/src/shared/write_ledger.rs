//! Shared session-scoped write-ledger replay and settle template for drive
//! and trash (CA-1).

use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
};

use mypikpak_domain::{drive::MutationReceiptId, error::DomainError, session::AccountScope};

use crate::limits::WRITE_LEDGER_CAPACITY;
use crate::session::SessionService;

pub(crate) trait ReplayEntry {
    type Outcome: Clone;
    type Captures: Clone;

    fn digest(&self) -> &str;

    fn outcome(&self) -> &Self::Outcome;

    fn receipt(&self) -> &MutationReceiptId;

    fn captures(&self) -> &Self::Captures;
}

pub(crate) trait SessionLedger {
    type Entry: ReplayEntry;

    fn select_session(&mut self, session_id: &str);

    fn fresh_receipt(&mut self) -> Result<MutationReceiptId, DomainError>;

    fn lookup(&self, key: &str) -> Option<&Self::Entry>;
}

pub(crate) type ReplayOutcome<T> = (u64, AccountScope, Option<T>);

pub(crate) struct ReceiptEntry<O, C> {
    pub(crate) digest: String,
    pub(crate) receipt: MutationReceiptId,
    pub(crate) outcome: O,
    pub(crate) captures: C,
}

impl<O: Clone, C: Clone> ReplayEntry for ReceiptEntry<O, C> {
    type Outcome = O;
    type Captures = C;

    fn digest(&self) -> &str {
        &self.digest
    }

    fn outcome(&self) -> &O {
        &self.outcome
    }

    fn receipt(&self) -> &MutationReceiptId {
        &self.receipt
    }

    fn captures(&self) -> &C {
        &self.captures
    }
}

pub(crate) struct ReceiptLedger<E> {
    session_id: String,
    sequence: u64,
    entries: HashMap<String, E>,
    order: VecDeque<String>,
}

impl<E> Default for ReceiptLedger<E> {
    fn default() -> Self {
        Self {
            session_id: String::new(),
            sequence: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }
}

impl<E: ReplayEntry> ReceiptLedger<E> {
    pub(crate) fn select_session(&mut self, session_id: &str) {
        if self.session_id != session_id {
            self.entries.clear();
            self.order.clear();
            self.sequence = 0;
            self.session_id = session_id.to_owned();
        }
    }

    pub(crate) fn lookup(&self, request_id: &str) -> Option<&E> {
        self.entries.get(request_id)
    }

    pub(crate) fn receipt_for(&self, request_id: &str) -> Option<&MutationReceiptId> {
        self.entries.get(request_id).map(ReplayEntry::receipt)
    }

    pub(crate) fn reconcile_entry(
        &self,
        receipt: &MutationReceiptId,
    ) -> Option<(E::Outcome, E::Captures)> {
        self.entries
            .values()
            .find(|entry| entry.receipt() == receipt)
            .map(|entry| (entry.outcome().clone(), entry.captures().clone()))
    }

    pub(crate) fn reconcile_entry_mut(&mut self, receipt: &MutationReceiptId) -> Option<&mut E> {
        self.entries
            .values_mut()
            .find(|entry| entry.receipt() == receipt)
    }

    pub(crate) fn record(&mut self, request_id: &str, entry: E) {
        if self.entries.len() == WRITE_LEDGER_CAPACITY
            && let Some(oldest) = self.order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        if self.entries.insert(request_id.to_owned(), entry).is_none() {
            self.order.push_back(request_id.to_owned());
        }
    }

    pub(crate) fn fresh_receipt(&mut self) -> Result<MutationReceiptId, DomainError> {
        let receipt = MutationReceiptId(format!("{}:{}", self.session_id, self.sequence));
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or(DomainError::StorageFailed)?;
        Ok(receipt)
    }
}

impl<E: ReplayEntry> SessionLedger for ReceiptLedger<E> {
    type Entry = E;

    fn select_session(&mut self, session_id: &str) {
        ReceiptLedger::select_session(self, session_id);
    }

    fn fresh_receipt(&mut self) -> Result<MutationReceiptId, DomainError> {
        ReceiptLedger::fresh_receipt(self)
    }

    fn lookup(&self, request_id: &str) -> Option<&E> {
        ReceiptLedger::lookup(self, request_id)
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    type TestEntry = ReceiptEntry<u64, u64>;

    fn entry(sequence: u64) -> TestEntry {
        ReceiptEntry {
            digest: format!("digest-{sequence}"),
            receipt: MutationReceiptId(format!("session:{sequence}")),
            outcome: sequence,
            captures: sequence,
        }
    }

    #[test]
    fn record_evicts_oldest_at_capacity() {
        let mut ledger = ReceiptLedger::<TestEntry>::default();
        for i in 0..WRITE_LEDGER_CAPACITY {
            ledger.record(&format!("key-{i}"), entry(i as u64));
        }
        ledger.record("newest", entry(u64::MAX));
        assert!(ledger.lookup("key-0").is_none());
        assert!(ledger.lookup("key-1").is_some());
        assert_eq!(
            ledger.lookup("newest").map(ReplayEntry::outcome),
            Some(&u64::MAX)
        );
        assert_eq!(ledger.entries.len(), WRITE_LEDGER_CAPACITY);
    }

    #[test]
    fn select_session_clears_entries_and_resets_sequence() {
        let mut ledger = ReceiptLedger::<TestEntry>::default();
        ledger.select_session("first");
        let first = ledger.fresh_receipt();
        assert_eq!(
            first.map(|receipt| receipt.0).ok().as_deref(),
            Some("first:0")
        );
        let second = ledger.fresh_receipt();
        assert_eq!(
            second.map(|receipt| receipt.0).ok().as_deref(),
            Some("first:1")
        );
        ledger.record("key", entry(3));
        assert!(ledger.lookup("key").is_some());
        ledger.select_session("second");
        assert!(ledger.lookup("key").is_none());
        let reset = ledger.fresh_receipt();
        assert_eq!(
            reset.map(|receipt| receipt.0).ok().as_deref(),
            Some("second:0")
        );
    }

    #[test]
    fn fresh_receipt_formats_and_increments() {
        let mut ledger = ReceiptLedger::<TestEntry>::default();
        ledger.select_session("session");
        for expected in ["session:0", "session:1", "session:2"] {
            let receipt = ledger.fresh_receipt();
            assert_eq!(
                receipt.map(|receipt| receipt.0).ok().as_deref(),
                Some(expected)
            );
        }
    }

    #[test]
    fn fresh_receipt_overflow_returns_storage_failed() {
        let mut ledger = ReceiptLedger::<TestEntry>::default();
        assert!(ledger.fresh_receipt().is_ok());
        ledger.sequence = u64::MAX;
        assert!(matches!(
            ledger.fresh_receipt(),
            Err(DomainError::StorageFailed)
        ));
    }
}

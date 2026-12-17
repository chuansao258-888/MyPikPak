use std::collections::{HashMap, VecDeque};

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, MutationReceiptId},
    error::DomainError,
    trash::RestoreOutcome,
};

use crate::shared::write_ledger::{ReplayEntry, SessionLedger};

use crate::limits::WRITE_LEDGER_CAPACITY as LEDGER_CAPACITY;

#[derive(Clone, Debug)]
pub(super) struct Capture {
    pub(super) name: String,
}

#[derive(Clone, Debug)]
pub(super) enum TrashOutcome {
    Remove {
        results: Vec<BatchItemResult>,
        timed_out: bool,
    },
    Restore {
        target: Option<EntryId>,
        outcome: Option<RestoreOutcome>,
        timed_out: bool,
    },
    Purge {
        results: Vec<BatchItemResult>,
    },
    Empty,
}

pub(super) struct TrashLedgerEntry {
    pub(super) digest: String,
    pub(super) receipt: MutationReceiptId,
    pub(super) outcome: TrashOutcome,
    pub(super) captures: HashMap<EntryId, Capture>,
}

#[derive(Default)]
pub(super) struct TrashWriteLedger {
    session_id: String,
    sequence: u64,
    entries: HashMap<String, TrashLedgerEntry>,
    order: VecDeque<String>,
}

impl TrashWriteLedger {
    pub(super) fn select_session(&mut self, session_id: &str) {
        if self.session_id != session_id {
            self.entries.clear();
            self.order.clear();
            self.sequence = 0;
            self.session_id = session_id.to_owned();
        }
    }

    pub(super) fn lookup(&self, key: &str) -> Option<&TrashLedgerEntry> {
        self.entries.get(key)
    }

    pub(super) fn receipt_for(&self, key: &str) -> Option<&MutationReceiptId> {
        self.entries.get(key).map(|entry| &entry.receipt)
    }

    pub(super) fn reconcile_entry(
        &self,
        receipt: &MutationReceiptId,
    ) -> Option<(TrashOutcome, HashMap<EntryId, Capture>)> {
        self.entries
            .values()
            .find(|entry| &entry.receipt == receipt)
            .map(|entry| (entry.outcome.clone(), entry.captures.clone()))
    }

    pub(super) fn reconcile_entry_mut(
        &mut self,
        receipt: &MutationReceiptId,
    ) -> Option<&mut TrashLedgerEntry> {
        self.entries
            .values_mut()
            .find(|entry| &entry.receipt == receipt)
    }

    pub(super) fn record(&mut self, key: &str, entry: TrashLedgerEntry) {
        if self.entries.len() == LEDGER_CAPACITY
            && let Some(oldest) = self.order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        if self.entries.insert(key.to_owned(), entry).is_none() {
            self.order.push_back(key.to_owned());
        }
    }

    pub(super) fn fresh_receipt(&mut self) -> Result<MutationReceiptId, DomainError> {
        let receipt = MutationReceiptId(format!("{}:{}", self.session_id, self.sequence));
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or(DomainError::StorageFailed)?;
        Ok(receipt)
    }
}

impl ReplayEntry for TrashLedgerEntry {
    type Outcome = TrashOutcome;

    fn digest(&self) -> &str {
        &self.digest
    }

    fn outcome(&self) -> &TrashOutcome {
        &self.outcome
    }
}

impl SessionLedger for TrashWriteLedger {
    type Entry = TrashLedgerEntry;

    fn select_session(&mut self, session_id: &str) {
        TrashWriteLedger::select_session(self, session_id);
    }

    fn fresh_receipt(&mut self) -> Result<MutationReceiptId, DomainError> {
        TrashWriteLedger::fresh_receipt(self)
    }

    fn lookup(&self, key: &str) -> Option<&TrashLedgerEntry> {
        TrashWriteLedger::lookup(self, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_receipt_overflow_returns_storage_failed() {
        let mut ledger = TrashWriteLedger::default();
        assert!(ledger.fresh_receipt().is_ok());
        ledger.sequence = u64::MAX;
        assert!(matches!(
            ledger.fresh_receipt(),
            Err(DomainError::StorageFailed)
        ));
    }
}

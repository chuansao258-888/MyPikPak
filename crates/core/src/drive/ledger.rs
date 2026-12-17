use std::collections::{HashMap, HashSet, VecDeque};

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, FolderCreateOutcome, MutationReceiptId, RenameOutcome},
    error::DomainError,
};

use crate::shared::write_ledger::{ReplayEntry, SessionLedger};

use super::write::Capture;

use crate::limits::WRITE_LEDGER_CAPACITY as LEDGER_CAPACITY;

#[derive(Clone, Debug)]
pub(super) enum BatchKind {
    Star {
        starred: bool,
    },
    Move {
        target: Option<EntryId>,
    },
    Copy {
        target: Option<EntryId>,
        before: Option<HashSet<EntryId>>,
    },
}

#[derive(Clone, Debug)]
pub(super) enum LedgerOutcome {
    Create {
        parent: Option<EntryId>,
        name: String,
        response: Option<FolderCreateOutcome>,
    },
    Rename {
        id: EntryId,
        new_name: String,
        response: Option<RenameOutcome>,
    },
    Batch {
        kind: BatchKind,
        results: Vec<BatchItemResult>,
        timed_out: bool,
    },
}

pub(super) struct LedgerEntry {
    pub(super) digest: String,
    pub(super) receipt: MutationReceiptId,
    pub(super) outcome: LedgerOutcome,
    pub(super) captures: HashMap<EntryId, Capture>,
}

#[derive(Default)]
pub(super) struct WriteLedger {
    session_id: String,
    sequence: u64,
    entries: HashMap<String, LedgerEntry>,
    order: VecDeque<String>,
}

impl WriteLedger {
    pub(super) fn select_session(&mut self, session_id: &str) {
        if self.session_id != session_id {
            self.entries.clear();
            self.order.clear();
            self.sequence = 0;
            self.session_id = session_id.to_owned();
        }
    }

    pub(super) fn lookup(&self, request_id: &str) -> Option<&LedgerEntry> {
        self.entries.get(request_id)
    }

    pub(super) fn receipt_for(&self, request_id: &str) -> Option<&MutationReceiptId> {
        self.entries.get(request_id).map(|entry| &entry.receipt)
    }

    pub(super) fn reconcile_entry(
        &self,
        receipt: &MutationReceiptId,
    ) -> Option<(LedgerOutcome, HashMap<EntryId, Capture>)> {
        self.entries
            .values()
            .find(|entry| &entry.receipt == receipt)
            .map(|entry| (entry.outcome.clone(), entry.captures.clone()))
    }

    pub(super) fn reconcile_entry_mut(
        &mut self,
        receipt: &MutationReceiptId,
    ) -> Option<&mut LedgerEntry> {
        self.entries
            .values_mut()
            .find(|entry| &entry.receipt == receipt)
    }

    pub(super) fn record(&mut self, request_id: &str, entry: LedgerEntry) {
        if self.entries.len() == LEDGER_CAPACITY
            && let Some(oldest) = self.order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        if self.entries.insert(request_id.to_owned(), entry).is_none() {
            self.order.push_back(request_id.to_owned());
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

impl ReplayEntry for LedgerEntry {
    type Outcome = LedgerOutcome;

    fn digest(&self) -> &str {
        &self.digest
    }

    fn outcome(&self) -> &LedgerOutcome {
        &self.outcome
    }
}

impl SessionLedger for WriteLedger {
    type Entry = LedgerEntry;

    fn select_session(&mut self, session_id: &str) {
        WriteLedger::select_session(self, session_id);
    }

    fn fresh_receipt(&mut self) -> Result<MutationReceiptId, DomainError> {
        WriteLedger::fresh_receipt(self)
    }

    fn lookup(&self, request_id: &str) -> Option<&LedgerEntry> {
        WriteLedger::lookup(self, request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_receipt_overflow_returns_storage_failed() {
        let mut ledger = WriteLedger::default();
        assert!(ledger.fresh_receipt().is_ok());
        ledger.sequence = u64::MAX;
        assert!(matches!(
            ledger.fresh_receipt(),
            Err(DomainError::StorageFailed)
        ));
    }
}

use std::collections::HashMap;

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, MutationReceiptId},
    trash::RestoreOutcome,
};

use crate::shared::write_ledger::{ReceiptLedger, ReplayEntry};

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

pub(super) type TrashWriteLedger = ReceiptLedger<TrashLedgerEntry>;

impl ReplayEntry for TrashLedgerEntry {
    type Outcome = TrashOutcome;
    type Captures = HashMap<EntryId, Capture>;

    fn digest(&self) -> &str {
        &self.digest
    }

    fn outcome(&self) -> &TrashOutcome {
        &self.outcome
    }

    fn receipt(&self) -> &MutationReceiptId {
        &self.receipt
    }

    fn captures(&self) -> &HashMap<EntryId, Capture> {
        &self.captures
    }
}

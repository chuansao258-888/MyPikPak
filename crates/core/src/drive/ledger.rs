use std::collections::{HashMap, HashSet};

use mypikpak_domain::drive::{
    BatchItemResult, EntryId, FolderCreateOutcome, MutationReceiptId, RenameOutcome,
};

use crate::shared::write_ledger::{ReceiptLedger, ReplayEntry};

use super::write::Capture;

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

pub(super) type WriteLedger = ReceiptLedger<LedgerEntry>;

impl ReplayEntry for LedgerEntry {
    type Outcome = LedgerOutcome;
    type Captures = HashMap<EntryId, Capture>;

    fn digest(&self) -> &str {
        &self.digest
    }

    fn outcome(&self) -> &LedgerOutcome {
        &self.outcome
    }

    fn receipt(&self) -> &MutationReceiptId {
        &self.receipt
    }

    fn captures(&self) -> &HashMap<EntryId, Capture> {
        &self.captures
    }
}

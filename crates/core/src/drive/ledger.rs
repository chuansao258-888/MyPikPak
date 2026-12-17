use std::collections::{HashMap, HashSet};

use mypikpak_domain::drive::{BatchItemResult, EntryId, FolderCreateOutcome, RenameOutcome};

use crate::shared::write_ledger::{ReceiptEntry, ReceiptLedger};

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

pub(super) type LedgerEntry = ReceiptEntry<LedgerOutcome, HashMap<EntryId, Capture>>;

pub(super) type WriteLedger = ReceiptLedger<LedgerEntry>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_ledger_alias_formats_receipt_in_session() {
        let mut ledger = WriteLedger::default();
        ledger.select_session("drive-session");
        let receipt = ledger.fresh_receipt();
        assert_eq!(
            receipt.map(|receipt| receipt.0).ok().as_deref(),
            Some("drive-session:0")
        );
        assert!(ledger.lookup("missing").is_none());
    }
}

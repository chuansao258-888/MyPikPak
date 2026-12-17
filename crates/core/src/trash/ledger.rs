use std::collections::HashMap;

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId},
    trash::RestoreOutcome,
};

use crate::shared::write_ledger::{ReceiptEntry, ReceiptLedger};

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

pub(super) type TrashLedgerEntry = ReceiptEntry<TrashOutcome, HashMap<EntryId, Capture>>;

pub(super) type TrashWriteLedger = ReceiptLedger<TrashLedgerEntry>;

#[cfg(test)]
mod tests {
    use mypikpak_domain::drive::MutationReceiptId;

    use super::*;

    #[test]
    fn trash_write_ledger_alias_clears_on_session_switch() {
        let mut ledger = TrashWriteLedger::default();
        ledger.select_session("trash-session");
        ledger.record(
            "key",
            TrashLedgerEntry {
                digest: "digest".into(),
                receipt: MutationReceiptId("trash-session:0".into()),
                outcome: TrashOutcome::Empty,
                captures: HashMap::new(),
            },
        );
        ledger.select_session("other-session");
        assert!(ledger.lookup("key").is_none());
        assert!(ledger.receipt_for("key").is_none());
    }
}

use std::{
    collections::{BTreeSet, HashMap},
    sync::Mutex,
};

use mypikpak_core::sync::lock;

/// Row-skip bookkeeping for drive list pages (R59-B-F2). A row that cannot be
/// read is counted, named by its field-level reason and skipped; it never fails
/// the page. Only a malformed envelope stays a `drive_invalid_response`.
#[derive(Default)]
pub(crate) struct RowSkips {
    inner: Mutex<HashMap<String, (u64, BTreeSet<&'static str>)>>,
}

impl RowSkips {
    /// Records one page's worth of rejected rows for `operation` and records
    /// the redacted diag line: stable operation, code, counter and field names
    /// — never entry ids, names or values.
    pub(crate) fn record(&self, operation: &str, reasons: &[&'static str]) {
        if reasons.is_empty() {
            return;
        }
        crate::diag::record(format!(
            "op={operation} code=rows_skipped count={} reason={}",
            reasons.len(),
            Self::summary(reasons)
        ));
        let mut seen = lock(&self.inner);
        let entry = seen.entry(operation.to_owned()).or_default();
        entry.0 += reasons.len() as u64;
        entry.1.extend(reasons.iter().copied());
    }

    /// Total rejected rows for `operation` and the union of field reasons.
    pub(crate) fn peek(&self, operation: &str) -> Option<(u64, String)> {
        let seen = lock(&self.inner);
        seen.get(operation).map(|(count, reasons)| {
            let merged: Vec<&'static str> = reasons.iter().copied().collect();
            (*count, Self::summary(&merged))
        })
    }

    fn summary(reasons: &[&'static str]) -> String {
        let mut unique: Vec<&'static str> = reasons.to_vec();
        unique.sort_unstable();
        unique.dedup();
        unique.join("+")
    }
}

pub(crate) use crate::wire::decode_row_entries as entries_and_reasons;

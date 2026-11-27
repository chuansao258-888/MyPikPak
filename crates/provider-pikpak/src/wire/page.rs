use serde::Deserialize;
use serde_json::Value;

use super::WireDecodeError;
use super::file::{FileWire, decode_entry};

/// Drive list envelope. Envelope shape stays strict — a `files` container or a
/// `next_page_token` of the wrong type makes the whole response unusable — but
/// rows are read one at a time so a single malformed row is skipped instead of
/// failing the page (R59-B-F2).
#[derive(Clone, Debug)]
pub struct PageWire {
    pub files: Option<Vec<FileWire>>,
    /// Field-level reasons for the rows that could not be read. Names only,
    /// never values, so they are safe to print in a `mypikpak-diag` line.
    pub rejected_rows: Vec<&'static str>,
    pub next_page_token: Option<String>,
    pub sync_time: Option<String>,
}

#[derive(Deserialize)]
struct PageEnvelope {
    #[serde(default)]
    files: Option<Vec<Value>>,
    #[serde(default)]
    next_page_token: Option<String>,
    #[serde(default)]
    sync_time: Option<String>,
}

pub fn decode_page(value: &Value) -> Result<PageWire, WireDecodeError> {
    let envelope: PageEnvelope =
        serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)?;
    let (files, rejected_rows) = match envelope.files {
        None => (None, Vec::new()),
        Some(rows) => {
            let mut files = Vec::with_capacity(rows.len());
            let mut rejected = Vec::new();
            for row in rows {
                if !row.is_object() {
                    rejected.push("row_object");
                    continue;
                }
                match serde_json::from_value::<FileWire>(row) {
                    Ok(file) => files.push(file),
                    // Every FileWire field reads leniently, so this is only
                    // reachable if a field loses its lenient reader.
                    Err(_) => rejected.push("row_field"),
                }
            }
            (Some(files), rejected)
        }
    };
    Ok(PageWire {
        files,
        rejected_rows,
        next_page_token: envelope.next_page_token,
        sync_time: envelope.sync_time,
    })
}

pub fn next_token(page: &PageWire) -> Option<String> {
    page.next_page_token.clone().filter(|s| !s.is_empty())
}

pub fn decode_files(
    page: &PageWire,
) -> Result<Vec<mypikpak_domain::drive::DriveEntry>, WireDecodeError> {
    page.files
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(decode_entry)
        .collect()
}

/// Decodes rows one at a time, returning the entries that survived plus the
/// field-level reasons of the rows that did not — on top of the reasons already
/// collected while reading the envelope (R59-B-F2). The caller in
/// `ops::row_skip` keeps the per-operation counters.
pub fn decode_row_entries(
    files: &[FileWire],
    mut rejected: Vec<&'static str>,
) -> (Vec<mypikpak_domain::drive::DriveEntry>, Vec<&'static str>) {
    let mut entries = Vec::with_capacity(files.len());
    for file in files {
        match decode_entry(file) {
            Ok(entry) => entries.push(entry),
            Err(error) => rejected.push(error.reason()),
        }
    }
    (entries, rejected)
}

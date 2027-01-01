//! `--json`: one document with `schemaVersion`, `account`, and `data` or
//! `error`; with `--follow` one line per change before it.

use mypikpak_domain::control::{ControlData, ControlError, ControlRow};
use serde_json::{Value, json};

const SCHEMA_VERSION: u32 = 1;

fn line(value: Value) -> String {
    format!("{value}\n")
}

pub(super) fn data_document(account: Option<&str>, data: Value) -> String {
    line(json!({ "schemaVersion": SCHEMA_VERSION, "account": account, "data": data }))
}

pub(super) fn error_document(account: Option<&str>, error: &ControlError) -> String {
    line(json!({ "schemaVersion": SCHEMA_VERSION, "account": account, "error": error }))
}

pub(super) fn partial_error_document(
    account: Option<&str>,
    error: &ControlError,
    rows: &[ControlRow],
) -> String {
    line(
        json!({ "schemaVersion": SCHEMA_VERSION, "account": account, "error": error, "items": rows }),
    )
}

pub(super) fn change_line(row: &ControlRow) -> String {
    line(json!({ "schemaVersion": SCHEMA_VERSION, "change": row }))
}

// reuse-ignore: renders existing control data as JSON
pub(super) fn result_data(app_version: &str, data: &ControlData, rows: &[ControlRow]) -> Value {
    if let ControlData::AppStatus {
        index,
        indexed_entries,
        index_updated_at,
    } = data
    {
        return json!({
            "appVersion": app_version,
            "index": index,
            "indexedEntries": indexed_entries,
            "indexUpdatedAt": index_updated_at,
        });
    }
    match data {
        ControlData::Quota(quota) => json!(quota),
        ControlData::Entry(entry) => json!(entry),
        ControlData::Listed { more, .. } => json!({ "items": rows, "more": more }),
        ControlData::Written { dry_run, .. } => json!({ "items": rows, "dryRun": dry_run }),
        ControlData::Job {
            id,
            rows: count,
            more,
        } => json!({ "id": id, "rows": count, "more": more, "items": rows }),
        ControlData::AppStatus { .. } => Value::Null,
    }
}

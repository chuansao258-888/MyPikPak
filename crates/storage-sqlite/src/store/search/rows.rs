use std::cmp::Reverse;

use rusqlite::types::Value;

use mypikpak_core::search::ports::{GenerationState, IndexedRow};
use mypikpak_domain::{
    error::DomainError,
    search::{CoverageCompleteness, CoverageReason, CoverageSource, SearchCoverage, SearchFilter},
};

pub(super) use crate::store::rows::{kind_from, kind_str};

pub(super) fn storage_error() -> DomainError {
    DomainError::StorageFailed
}

pub(super) fn newest_first_key(row: &IndexedRow) -> (Reverse<i64>, &str) {
    (
        Reverse(row.modified_at_ms.unwrap_or(-1)),
        row.entry_id.as_str(),
    )
}

pub(super) fn in_placeholders(first: usize, count: usize) -> String {
    (0..count)
        .map(|index| format!("?{}", index + first))
        .collect::<Vec<_>>()
        .join(",")
}

pub(super) fn account_generation_values(
    account: &str,
    generation: i64,
    ids: &[String],
) -> Vec<Value> {
    let mut values = Vec::with_capacity(ids.len() + 2);
    values.push(Value::Text(account.to_owned()));
    values.push(Value::Integer(generation));
    values.extend(ids.iter().cloned().map(Value::Text));
    values
}

pub(super) fn state_from(value: &str) -> Result<GenerationState, DomainError> {
    match value {
        "building" => Ok(GenerationState::Building),
        "active" => Ok(GenerationState::Active),
        "failed" => Ok(GenerationState::Failed),
        _ => Err(storage_error()),
    }
}

pub(super) fn coverage_of(
    coverage: &str,
    reason: Option<&str>,
) -> Result<SearchCoverage, DomainError> {
    let completeness = match coverage {
        "complete" => CoverageCompleteness::Complete,
        "partial" => CoverageCompleteness::Partial,
        _ => return Err(storage_error()),
    };
    let reason = match reason {
        Some("limit") => Some(CoverageReason::Limit),
        None => None,
        Some(_) => return Err(storage_error()),
    };
    Ok(SearchCoverage {
        source: CoverageSource::Local,
        completeness,
        reason,
    })
}

pub(super) fn filter_clause(filter: SearchFilter) -> &'static str {
    match filter {
        SearchFilter::Starred => "AND starred = 1",
        SearchFilter::Audio => "AND category = 'audio'",
        SearchFilter::Image => "AND category = 'image'",
        SearchFilter::Video => "AND category = 'video'",
        SearchFilter::Folder => "AND entry_kind = 'folder'",
        SearchFilter::Shared => "AND shared = 1",
        SearchFilter::Uploaded => "AND uploaded = 1",
    }
}

pub(super) const ROW_COLUMNS: &str = "entry_id, parent_id, display_name, folded_name, entry_kind, category, \
     size_bytes, content_hash, modified_at, created_at, starred, width, height";

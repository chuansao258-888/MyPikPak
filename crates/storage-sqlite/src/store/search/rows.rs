use mypikpak_core::search::ports::GenerationState;
use mypikpak_domain::{
    drive::EntryKind,
    error::DomainError,
    search::{CoverageCompleteness, CoverageReason, CoverageSource, SearchCoverage, SearchFilter},
};

pub(super) fn storage_error() -> DomainError {
    DomainError::StorageFailed
}

pub(super) fn kind_str(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Folder => "folder",
        EntryKind::File => "file",
    }
}

pub(super) fn kind_from(value: &str) -> Result<EntryKind, DomainError> {
    match value {
        "folder" => Ok(EntryKind::Folder),
        "file" => Ok(EntryKind::File),
        _ => Err(storage_error()),
    }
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

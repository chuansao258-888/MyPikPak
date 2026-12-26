use std::collections::{HashMap, HashSet};

use mypikpak_domain::library::{LibraryWork, WorkState};

use super::code_kind_for;

/// Result of the pure LIB-B02 diff between the stored works and the rows
/// discovered from the active generation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscoveryDiff {
    /// Works found for the first time (INSERT).
    pub inserted: Vec<LibraryWork>,
    /// Discovered works whose stored row must change (UPDATE).
    pub updated: Vec<LibraryWork>,
    /// Works to hide as `outside` (folder exists but is unreachable from roots).
    pub outside: Vec<String>,
    /// Works to hide as `missing` (entry gone; last parent fully covered).
    pub missing: Vec<String>,
}

/// State a work returns to when it reappears after `missing`/`outside`
/// (LIB-B02 / LIB1A-F16): derived from the retained metadata, never reset.
fn returned_state(previous: &LibraryWork, merged_code: Option<&str>) -> WorkState {
    if previous.has_nfo {
        WorkState::Nfo
    } else if previous.has_scraped_metadata {
        WorkState::Scraped
    } else if merged_code.is_none() {
        WorkState::NoCode
    } else {
        WorkState::Unscraped
    }
}

/// LIB-B02 pure diff.
///
/// - `existing` is every stored row in scope, including `last_parent_id` and
///   the metadata flags used for the return-from-missing derivation.
/// - `discovered` is the active-generation snapshot (state `unscraped`/`no_code`,
///   `visible = true`, current parent in `last_parent_id`).
/// - `confirmed_outside` / `confirmed_missing` hold the work folder ids whose
///   non-discovery is confirmed per LIB-B02: outside = the folder entry exists
///   in the active generation but traces to no library root (or sits under a
///   root with complete coverage while holding no direct video); missing = the
///   entry is gone AND `last_parent_id` is in the active generation with
///   `search_folder_coverage.complete = 1`. Anything else stays unknown and
///   keeps its stored state untouched.
/// - `ambiguous` holds the discovered folders whose videos carry several
///   numbers (LIB-B69); only these lose a stored number.
pub fn discovery_diff(
    existing: &[LibraryWork],
    discovered: &[LibraryWork],
    confirmed_outside: &HashSet<String>,
    confirmed_missing: &HashSet<String>,
    ambiguous: &HashSet<String>,
) -> DiscoveryDiff {
    let old = existing
        .iter()
        .map(|work| (work.folder_id.as_str(), work))
        .collect::<HashMap<_, _>>();
    let found = discovered
        .iter()
        .map(|work| work.folder_id.as_str())
        .collect::<HashSet<_>>();
    let mut diff = DiscoveryDiff::default();
    for new in discovered {
        let Some(previous) = old.get(new.folder_id.as_str()) else {
            diff.inserted.push(new.clone());
            continue;
        };
        let mut value = new.clone();
        value.manual_code = previous.manual_code.clone();
        value.title = previous.title.clone().or(value.title);
        value.release_date = previous.release_date.clone().or(value.release_date);
        let manual_code = previous.manual_code.clone().filter(|code| !code.is_empty());
        let written = previous.has_nfo || previous.has_scraped_metadata;
        // LIB-B69: the new rule can drop a number an older version stored.
        let dropped = ambiguous.contains(&new.folder_id) && manual_code.is_none() && !written;
        value.code = if dropped {
            None
        } else {
            previous.code.clone().or(value.code)
        };
        // CRX-1: the kind follows the effective code (`manual_code` first,
        // else the retained code); the discovered kind is used only while the
        // effective code is still the discovered code.
        let effective_code = manual_code.or_else(|| value.code.clone());
        value.code_kind = effective_code.as_deref().map(|code| {
            let discovered_matches = new.code.as_deref() == Some(code);
            match new.code_kind.clone() {
                Some(kind) if discovered_matches => kind,
                _ => code_kind_for(code).as_str().to_owned(),
            }
        });
        value.discovered_at_ms = previous.discovered_at_ms;
        value.has_nfo = previous.has_nfo;
        value.has_scraped_metadata = previous.has_scraped_metadata;
        value.state = if dropped {
            WorkState::NoCode
        } else if matches!(previous.state, WorkState::Missing | WorkState::Outside) {
            returned_state(previous, effective_code.as_deref())
        } else if previous.state == WorkState::NoCode && effective_code.is_some() {
            // LC-44: 无番号 is only possible without an effective code; a stored
            // or manual code repairs the row at the next discovery.
            WorkState::Unscraped
        } else {
            previous.state
        };
        if is_changed(previous, &value) {
            diff.updated.push(value);
        }
    }
    for old in existing {
        if found.contains(old.folder_id.as_str()) {
            continue;
        }
        if confirmed_missing.contains(&old.folder_id)
            && (old.state != WorkState::Missing || old.visible)
        {
            diff.missing.push(old.folder_id.clone());
        } else if confirmed_outside.contains(&old.folder_id)
            && (old.state != WorkState::Outside || old.visible)
        {
            diff.outside.push(old.folder_id.clone());
        }
    }
    diff
}

/// True when a discovered snapshot forces a stored column to change. Sync
/// writes only `root_id`, `state`, `visible`, `code` (fill or LIB-B69 clear),
/// `code_kind` (follows the effective code, CRX-1), `last_parent_id` and
/// `updated_at`.
fn is_changed(previous: &LibraryWork, next: &LibraryWork) -> bool {
    previous.root_id != next.root_id
        || previous.state != next.state
        || previous.visible != next.visible
        || previous.last_parent_id != next.last_parent_id
        || previous.code != next.code
        || previous.code_kind != next.code_kind
}

/// Works that were seen in the index this sync but whose state must only
/// refresh `last_parent_id` (not discovered, not confirmed outside/missing).
/// LIB-B02: every sync records the work's current parent so a later
/// disappearance can be decided.
pub fn parent_refresh(
    existing: &[LibraryWork],
    parents: &HashMap<String, Option<String>>,
) -> Vec<(String, Option<String>)> {
    existing
        .iter()
        .filter_map(|work| {
            let parent = parents.get(&work.folder_id)?;
            (work.last_parent_id.as_ref() != parent.as_ref())
                .then(|| (work.folder_id.clone(), parent.clone()))
        })
        .collect()
}

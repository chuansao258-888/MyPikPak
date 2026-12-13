use std::collections::HashSet;

use mypikpak_domain::library::{LibraryWork, WorkState};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscoveryDiff {
    pub upsert: Vec<LibraryWork>,
    pub outside: Vec<String>,
    pub missing: Vec<String>,
}

/// Pure diff helper used by the discovery worker. Unknown coverage never
/// downgrades an existing work; only confirmed complete coverage yields missing.
pub fn discovery_diff(
    existing: &[LibraryWork],
    discovered: &[LibraryWork],
    confirmed_outside: &HashSet<String>,
    confirmed_missing: &HashSet<String>,
) -> DiscoveryDiff {
    let old = existing
        .iter()
        .map(|w| (w.folder_id.as_str(), w))
        .collect::<std::collections::HashMap<_, _>>();
    let found = discovered
        .iter()
        .map(|w| w.folder_id.as_str())
        .collect::<HashSet<_>>();
    let upsert = discovered
        .iter()
        .map(|new| {
            let mut value = new.clone();
            if let Some(previous) = old.get(new.folder_id.as_str()) {
                value.manual_code = previous.manual_code.clone().or(value.manual_code);
                value.title = previous.title.clone().or(value.title);
                value.release_date = previous.release_date.clone().or(value.release_date);
                if previous.state != WorkState::Missing && previous.state != WorkState::Outside {
                    value.state = previous.state;
                }
            }
            value
        })
        .collect();
    let mut diff = DiscoveryDiff {
        upsert,
        ..DiscoveryDiff::default()
    };
    for old in existing {
        if found.contains(old.folder_id.as_str()) {
            continue;
        }
        if confirmed_missing.contains(&old.folder_id) {
            diff.missing.push(old.folder_id.clone());
        } else if confirmed_outside.contains(&old.folder_id) {
            diff.outside.push(old.folder_id.clone());
        }
    }
    diff
}

pub fn apply_discovery_diff(diff: &mut DiscoveryDiff, new_works: Vec<LibraryWork>) {
    for mut work in new_works {
        if work.state == WorkState::Missing {
            work.visible = false;
        }
        diff.upsert.push(work);
    }
}

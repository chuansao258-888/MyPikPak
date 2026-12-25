use std::collections::{HashMap, HashSet};

use mypikpak_domain::{
    drive::{DriveEntry, EntryKind},
    error::DomainError,
};

use crate::rows;

pub(super) const FIXTURE: &str = include_str!("../../../../specs/fixtures/drive/entries.tsv");
pub(super) const DUPLICATE_FOLDER: &str = "fixture-folder-dup";
pub(super) const TRAVEL_FOLDER: &str = "fixture-folder-travel";
pub(super) const ROOT_LABEL: &str = "全部文件";
pub(super) const CREATED_TIME: &str = "2026-11-23T10:00:00+08:00";

#[derive(Clone, Debug)]
pub struct Node {
    pub(crate) entry: DriveEntry,
    pub(crate) parent: Option<String>,
    /// LC-35: an unfinished upload placeholder answers `EntryPhase::Pending`
    /// until the upload completes.
    pub(crate) pending: bool,
}

pub type Tree = HashMap<String, HashMap<String, Node>>;

// Children are ordered by ID so synthetic copy IDs remain deterministic.
pub(crate) fn subtree_ids(nodes: &HashMap<String, Node>, root: &str) -> Vec<String> {
    let mut ordered = vec![root.to_owned()];
    let mut seen = HashSet::from([root.to_owned()]);
    let mut cursor = 0;
    while cursor < ordered.len() {
        let mut children: Vec<_> = nodes
            .iter()
            .filter(|(id, node)| {
                node.parent.as_ref() == ordered.get(cursor) && seen.insert((*id).clone())
            })
            .map(|(id, _)| id.clone())
            .collect();
        children.sort_unstable();
        ordered.extend(children);
        cursor += 1;
    }
    ordered
}

/// `target` must be the root (`None`) or an existing folder.
pub(crate) fn require_folder(
    tree: &Tree,
    account: &str,
    target: Option<&str>,
) -> Result<(), DomainError> {
    let Some(id) = target else { return Ok(()) };
    tree.get(account)
        .and_then(|nodes| nodes.get(id))
        .filter(|node| node.entry.kind == EntryKind::Folder)
        .map(|_| ())
        .ok_or(DomainError::DriveNotFound)
}

pub(crate) fn load_tree() -> Tree {
    let mut tree: Tree = HashMap::new();
    for line in FIXTURE.lines() {
        let Some(row) = rows::tree_row(line).filter(|row| row.extra.is_empty()) else {
            continue;
        };
        tree.entry(row.account.into()).or_default().insert(
            row.entry.id.0.clone(),
            Node {
                entry: row.entry,
                parent: (row.parent != "__root__").then(|| row.parent.into()),
                pending: false,
            },
        );
    }
    tree
}

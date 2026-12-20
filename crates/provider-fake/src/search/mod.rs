pub mod remote;
pub mod source;

pub use remote::{FakeSearchRemote, SearchRemoteScenario};
pub use source::{ChangeRecord, FakeSearchSource, PARTIAL_LIMIT_CHILDREN, SearchScenario};

use std::collections::HashMap;

use mypikpak_domain::drive::DriveEntry;

use crate::rows;

const TREE: &str = include_str!("../../../../specs/fixtures/search/tree.tsv");
pub(crate) const ROOT_KEY: &str = "__root__";
pub(crate) use crate::limits::PAGE_WIDTH;

#[derive(Clone)]
pub(crate) struct Child {
    pub(crate) entry: DriveEntry,
    pub(crate) parent: String,
    pub(crate) shared: bool,
    pub(crate) uploaded: bool,
}

/// account -> parent key -> children
pub(crate) type SearchTree = HashMap<String, HashMap<String, Vec<Child>>>;

pub(crate) fn load_tree() -> SearchTree {
    let mut tree: SearchTree = HashMap::new();
    for line in TREE.lines().filter(|line| !line.starts_with('#')) {
        let Some(row) = rows::tree_row(line) else {
            continue;
        };
        let [shared, uploaded] = row.extra[..] else {
            continue;
        };
        tree.entry(row.account.into())
            .or_default()
            .entry(row.parent.into())
            .or_default()
            .push(Child {
                entry: row.entry,
                parent: row.parent.into(),
                shared: shared == "1",
                uploaded: uploaded == "1",
            });
    }
    tree
}

pub(crate) fn sort_children(children: &mut [Child]) {
    children.sort_by(|a, b| {
        b.entry
            .modified_at
            .clone()
            .unwrap_or_default()
            .cmp(&a.entry.modified_at.clone().unwrap_or_default())
            .then_with(|| a.entry.id.0.cmp(&b.entry.id.0))
    });
}

pub mod remote;
pub mod source;

pub use remote::{FakeSearchRemote, SearchRemoteScenario};
pub use source::{ChangeRecord, FakeSearchSource, PARTIAL_LIMIT_CHILDREN, SearchScenario};

use std::collections::HashMap;

use mypikpak_domain::drive::{DriveEntry, EntryCategory, EntryId, EntryKind};

const TREE: &str = include_str!("../../../../specs/fixtures/search/tree.tsv");
pub(crate) const PAGE_WIDTH: usize = 6;
pub(crate) const ROOT_KEY: &str = "__root__";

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
        let columns: Vec<_> = line.split('\t').collect();
        let [
            account,
            parent,
            id,
            name,
            category,
            size,
            time,
            starred,
            shared,
            uploaded,
        ] = columns[..]
        else {
            panic!("invalid synthetic search tree record");
        };
        let category = match category {
            "folder" => EntryCategory::Folder,
            "video" => EntryCategory::Video,
            "image" => EntryCategory::Image,
            "audio" => EntryCategory::Audio,
            "doc" => EntryCategory::Doc,
            "archive" => EntryCategory::Archive,
            "other" => EntryCategory::Other,
            _ => panic!("invalid synthetic search tree category"),
        };
        tree.entry(account.into())
            .or_default()
            .entry(parent.into())
            .or_default()
            .push(Child {
                entry: DriveEntry {
                    width: (category == EntryCategory::Image).then_some(1920),
                    height: (category == EntryCategory::Image).then_some(1080),
                    id: EntryId(id.into()),
                    name: name.into(),
                    kind: if category == EntryCategory::Folder {
                        EntryKind::Folder
                    } else {
                        EntryKind::File
                    },
                    category,
                    size_bytes: (!size.is_empty()).then(|| size.parse().expect("synthetic size")),
                    content_hash: None,
                    modified_at: (!time.is_empty()).then(|| time.into()),
                    created_at: (!time.is_empty()).then(|| time.into()),
                    starred: starred == "1",
                },
                parent: parent.into(),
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

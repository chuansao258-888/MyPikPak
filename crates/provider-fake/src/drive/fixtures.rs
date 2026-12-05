use std::collections::{HashMap, HashSet};

use mypikpak_domain::drive::{DriveEntry, EntryCategory, EntryId, EntryKind};

const FIXTURE: &str = include_str!("../../../../specs/fixtures/drive/entries.tsv");
pub(super) const DUPLICATE_FOLDER: &str = "fixture-folder-dup";
pub(super) const TRAVEL_FOLDER: &str = "fixture-folder-travel";
pub(super) const ROOT_LABEL: &str = "全部文件";
pub(super) const CREATED_TIME: &str = "2026-11-23T10:00:00+08:00";

#[derive(Clone, Debug)]
pub struct Node {
    pub(crate) entry: DriveEntry,
    pub(crate) parent: Option<String>,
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

pub(crate) fn load_tree() -> Tree {
    let mut tree: Tree = HashMap::new();
    for line in FIXTURE.lines() {
        let columns: Vec<_> = line.split('\t').collect();
        let [account, parent, id, name, category, size, time, starred] = columns[..] else {
            panic!("invalid synthetic drive record");
        };
        let category = match category {
            "folder" => EntryCategory::Folder,
            "video" => EntryCategory::Video,
            "image" => EntryCategory::Image,
            "audio" => EntryCategory::Audio,
            "doc" => EntryCategory::Doc,
            "archive" => EntryCategory::Archive,
            "other" => EntryCategory::Other,
            _ => panic!("invalid synthetic drive category"),
        };
        tree.entry(account.into()).or_default().insert(
            id.into(),
            Node {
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
                    size_bytes: (!size.is_empty())
                        .then(|| size.parse().expect("synthetic drive size")),
                    content_hash: None,
                    modified_at: (!time.is_empty()).then(|| time.into()),
                    created_at: (!time.is_empty()).then(|| time.into()),
                    starred: starred == "1",
                },
                parent: (parent != "__root__").then(|| parent.into()),
            },
        );
    }
    tree
}

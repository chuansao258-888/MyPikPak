use std::collections::HashMap;

use mypikpak_domain::{
    drive::{EntryCategory, EntryId, EntryKind},
    trash::TrashEntry,
};

pub(super) const FIXTURE: &str = include_str!("../../../../specs/fixtures/trash/items.tsv");
pub(super) const ROOT_LABEL: &str = "全部文件";
pub(super) const DELETED_TIME: &str = "2026-11-23T09:30:00+08:00";
pub(super) const CREATED_TIME: &str = "2026-11-23T10:00:00+08:00";

pub(super) fn load_items() -> HashMap<String, Vec<TrashEntry>> {
    let mut items: HashMap<String, Vec<TrashEntry>> = HashMap::new();
    for line in FIXTURE.lines() {
        let columns: Vec<_> = line.split('\t').collect();
        let [
            account,
            id,
            name,
            kind,
            category,
            size,
            deleted_at,
            original_parent,
            path_label,
        ] = columns[..]
        else {
            panic!("invalid synthetic trash record");
        };
        let kind = match kind {
            "folder" => EntryKind::Folder,
            "file" => EntryKind::File,
            _ => panic!("invalid synthetic trash kind"),
        };
        let category = match category {
            "folder" => EntryCategory::Folder,
            "video" => EntryCategory::Video,
            "image" => EntryCategory::Image,
            "audio" => EntryCategory::Audio,
            "doc" => EntryCategory::Doc,
            "archive" => EntryCategory::Archive,
            "other" => EntryCategory::Other,
            _ => panic!("invalid synthetic trash category"),
        };
        items.entry(account.into()).or_default().push(TrashEntry {
            id: EntryId(id.into()),
            name: name.into(),
            kind,
            category,
            size_bytes: (!size.is_empty()).then(|| size.parse().expect("synthetic trash size")),
            deleted_at: (!deleted_at.is_empty()).then(|| deleted_at.into()),
            original_parent_id: (original_parent != "__root__")
                .then(|| EntryId(original_parent.into())),
            original_path_label: path_label.into(),
            retention_label: None,
        });
    }
    items
}

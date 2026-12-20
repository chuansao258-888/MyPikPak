use std::collections::HashMap;

use mypikpak_domain::{
    drive::{EntryId, EntryKind},
    trash::TrashEntry,
};

use crate::rows;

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
            continue;
        };
        let kind = match kind {
            "folder" => EntryKind::Folder,
            "file" => EntryKind::File,
            _ => continue,
        };
        let (Some(category), Some(size_bytes)) = (rows::category(category), rows::size(size))
        else {
            continue;
        };
        items.entry(account.into()).or_default().push(TrashEntry {
            id: EntryId(id.into()),
            name: name.into(),
            kind,
            category,
            size_bytes,
            deleted_at: (!deleted_at.is_empty()).then(|| deleted_at.into()),
            original_parent_id: (original_parent != "__root__")
                .then(|| EntryId(original_parent.into())),
            original_path_label: path_label.into(),
            retention_label: None,
        });
    }
    items
}

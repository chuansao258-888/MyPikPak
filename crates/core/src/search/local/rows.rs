use mypikpak_domain::{
    drive::{DriveEntry, EntryId, FilterCategory},
    time::format_rfc3339_utc_ms,
};

pub(crate) fn row_to_entry(row: crate::search::ports::IndexedRow) -> DriveEntry {
    DriveEntry {
        width: row.width,
        height: row.height,
        id: EntryId(row.entry_id),
        name: row.display_name,
        kind: row.entry_kind,
        category: row.category,
        size_bytes: row.size_bytes,
        content_hash: row.content_hash,
        modified_at: row.modified_at_ms.map(format_rfc3339_utc_ms),
        created_at: row.created_at_ms.map(format_rfc3339_utc_ms),
        starred: row.starred,
    }
}

pub(crate) fn filter_entries(items: &mut Vec<DriveEntry>, filter: FilterCategory) {
    items.retain(|entry| match filter {
        FilterCategory::All => true,
        FilterCategory::Folder => entry.kind == mypikpak_domain::drive::EntryKind::Folder,
        FilterCategory::Video => entry.category == mypikpak_domain::drive::EntryCategory::Video,
        FilterCategory::File => entry.kind == mypikpak_domain::drive::EntryKind::File,
    });
}

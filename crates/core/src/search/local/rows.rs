use mypikpak_domain::{
    drive::{DriveEntry, EntryId, FilterCategory},
    time::{format_rfc3339_utc_ms, parse_rfc3339_utc_ms},
};

use crate::search::{
    fold::fold_name,
    ports::{IndexPatch, IndexedEntry},
};

/// Builds the index row for one drive entry; shared by the write-through
/// decorator and the foreground upsert wrapper.
// reuse-ignore: DriveEntry -> IndexedEntry builder; row_to_entry maps the opposite direction (IndexedRow -> DriveEntry)
pub(crate) fn indexed_from_drive_entry(
    entry: &DriveEntry,
    parent_id: Option<&EntryId>,
) -> IndexedEntry {
    IndexedEntry {
        width: entry.width,
        height: entry.height,
        entry_id: entry.id.0.clone(),
        parent_id: parent_id.map(|id| id.0.clone()),
        display_name: entry.name.clone(),
        folded_name: fold_name(&entry.name),
        entry_kind: entry.kind,
        category: entry.category,
        size_bytes: entry.size_bytes,
        content_hash: entry.content_hash.clone(),
        modified_at_ms: parse_rfc3339_utc_ms(entry.modified_at.as_deref()),
        created_at_ms: parse_rfc3339_utc_ms(entry.created_at.as_deref()),
        starred: entry.starred,
        shared: None,
        uploaded: None,
    }
}

pub(crate) fn rename_entry_patch(entry: &DriveEntry) -> IndexPatch {
    IndexPatch::Rename {
        entry_id: entry.id.0.clone(),
        display_name: entry.name.clone(),
        folded_name: fold_name(&entry.name),
        modified_at_ms: parse_rfc3339_utc_ms(entry.modified_at.as_deref()),
    }
}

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
    // FB-20 / GATE-C1: scrape staging files are never user-visible.
    items.retain(|entry| {
        !mypikpak_domain::drive::is_internal_staging_name(&entry.name)
            && match filter {
                FilterCategory::All => true,
                FilterCategory::Folder => entry.kind == mypikpak_domain::drive::EntryKind::Folder,
                FilterCategory::Video => {
                    entry.category == mypikpak_domain::drive::EntryCategory::Video
                }
                FilterCategory::File => entry.kind == mypikpak_domain::drive::EntryKind::File,
            }
    });
}

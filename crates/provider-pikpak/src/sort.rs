use mypikpak_domain::drive::{DriveEntry, SortDirection, SortField};

pub fn sort_entries(
    items: &mut [DriveEntry],
    field: SortField,
    direction: SortDirection,
    folders_first: bool,
) {
    items.sort_by(|a, b| {
        let folder = folders_first.then_some(match (a.kind, b.kind) {
            (
                mypikpak_domain::drive::EntryKind::Folder,
                mypikpak_domain::drive::EntryKind::File,
            ) => std::cmp::Ordering::Less,
            (
                mypikpak_domain::drive::EntryKind::File,
                mypikpak_domain::drive::EntryKind::Folder,
            ) => std::cmp::Ordering::Greater,
            _ => std::cmp::Ordering::Equal,
        });
        if let Some(folder) = folder.filter(|order| *order != std::cmp::Ordering::Equal) {
            return folder;
        }
        let ordering = match field {
            SortField::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            SortField::ModifiedAt => a.modified_at.cmp(&b.modified_at),
            SortField::SizeBytes => a.size_bytes.cmp(&b.size_bytes),
        };
        if ordering != std::cmp::Ordering::Equal {
            return if direction == SortDirection::Asc {
                ordering
            } else {
                ordering.reverse()
            };
        }
        a.id.0.cmp(&b.id.0)
    });
}

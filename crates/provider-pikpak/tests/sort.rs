#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_domain::drive::{
    DriveEntry, EntryCategory, EntryId, EntryKind, SortDirection, SortField,
};
use mypikpak_domain::drive_sort::sort_entries;

fn entry(
    id: &str,
    name: &str,
    size: Option<u64>,
    modified: Option<&str>,
    kind: EntryKind,
) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(id.into()),
        name: name.into(),
        kind,
        category: if kind == EntryKind::Folder {
            EntryCategory::Folder
        } else {
            EntryCategory::Other
        },
        size_bytes: size,
        content_hash: None,
        modified_at: modified.map(str::to_owned),
        created_at: None,
        starred: false,
    }
}

#[test]
fn sorts_each_core_field_and_direction_with_stable_id_ties() {
    for field in [SortField::Name, SortField::ModifiedAt, SortField::SizeBytes] {
        let mut items = vec![
            entry("b", "same", Some(2), Some("t"), EntryKind::File),
            entry("a", "same", Some(2), Some("t"), EntryKind::File),
            entry("f", "first", Some(1), Some("a"), EntryKind::Folder),
        ];
        sort_entries(&mut items, field, SortDirection::Asc, true);
        assert_eq!(items[0].kind, EntryKind::Folder);
        assert!(
            items.iter().position(|item| item.id.0 == "a")
                < items.iter().position(|item| item.id.0 == "b")
        );
        sort_entries(&mut items, field, SortDirection::Desc, false);
        assert!(
            items.iter().position(|item| item.id.0 == "a")
                < items.iter().position(|item| item.id.0 == "b")
        );
    }
}

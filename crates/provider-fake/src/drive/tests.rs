use mypikpak_domain::{
    drive::{
        DriveListQuery, DrivePage, EntryCategory, EntryId, EntryKind, FilterCategory,
        SortDirection, SortField,
    },
    error::DomainError,
};

use super::browse::compare_entries;
use super::fixtures::{FIXTURE, TRAVEL_FOLDER, load_tree, subtree_ids};
use super::scenarios::DriveScenario;
use super::state::FakeDrive;

#[test]
fn folder_copy_preserves_source_identity_and_clones_nested_contents() {
    let api = FakeDrive::default();
    let account = "synthetic-a";
    let source = EntryId(TRAVEL_FOLDER.into());
    let target = EntryId("travel-folder-sub".into());
    let results = api
        .copy_entries(account, std::slice::from_ref(&source), Some(&target))
        .unwrap();
    assert_eq!(results[0].entry_id, source);
    let tree = api.tree.lock().unwrap();
    let nodes = &tree[account];
    let copy = nodes
        .values()
        .find(|node| {
            node.parent.as_deref() == Some(target.0.as_str()) && node.entry.name == "旅行照片"
        })
        .unwrap();
    assert_ne!(copy.entry.id, source);
    let descendants = subtree_ids(nodes, &copy.entry.id.0);
    assert_eq!(descendants.len(), 8);
    assert!(
        descendants
            .iter()
            .any(|id| nodes[id].entry.name == "灯塔晨光.jpg")
    );
    assert!(nodes.contains_key("sub-img-1"));
}
use std::collections::HashSet;

#[test]
fn fixture_paginates_every_sort_after_filtering_the_whole_directory() {
    let api = FakeDrive::default();
    let account = "synthetic-a";
    for folders_first in [true, false] {
        for sort_field in [SortField::Name, SortField::SizeBytes, SortField::ModifiedAt] {
            for sort_direction in [SortDirection::Asc, SortDirection::Desc] {
                let mut query = DriveListQuery {
                    folders_first,
                    sort_field,
                    sort_direction,
                    ..Default::default()
                };
                let first = api.list(account, &query).unwrap();
                assert_eq!(first.items.len(), 8);
                query.cursor = first.next_cursor;
                let second = api.list(account, &query).unwrap();
                assert_eq!(second.next_cursor, None);
                let combined: Vec<_> = first.items.into_iter().chain(second.items).collect();
                assert_eq!(combined.len(), 16);
                assert_eq!(
                    combined
                        .iter()
                        .map(|entry| &entry.id)
                        .collect::<HashSet<_>>()
                        .len(),
                    16
                );
                assert!(
                    combined.windows(2).all(|entries| compare_entries(
                        &entries[0],
                        &entries[1],
                        &query
                    )
                    .is_lt())
                );
                for category in [
                    EntryCategory::Folder,
                    EntryCategory::Video,
                    EntryCategory::Image,
                    EntryCategory::Audio,
                    EntryCategory::Doc,
                    EntryCategory::Archive,
                    EntryCategory::Other,
                ] {
                    assert!(combined.iter().any(|entry| entry.category == category));
                }
                if folders_first {
                    assert!(
                        combined[..5]
                            .iter()
                            .all(|entry| entry.kind == EntryKind::Folder)
                    );
                }
                let null = combined
                    .iter()
                    .find(|entry| entry.id.0 == "fixture-other-null")
                    .unwrap();
                assert!(null.modified_at.is_none() && null.size_bytes.is_none());
            }
        }
    }
    let videos = api
        .list(
            account,
            &DriveListQuery {
                filter_category: FilterCategory::Video,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        videos
            .items
            .iter()
            .map(|entry| entry.id.0.as_str())
            .collect::<Vec<_>>(),
        ["fixture-video-1", "fixture-video-2"]
    );
    assert!(videos.next_cursor.is_none());
    let mut travel = DriveListQuery {
        parent_id: Some(EntryId(TRAVEL_FOLDER.into())),
        filter_category: FilterCategory::File,
        ..Default::default()
    };
    let first = api.list(account, &travel).unwrap();
    assert_eq!(first.items.len(), 4);
    assert!(
        first
            .items
            .iter()
            .all(|entry| entry.kind == EntryKind::File)
    );
    travel.cursor = first.next_cursor;
    assert_eq!(api.list(account, &travel).unwrap().items.len(), 1);
}

#[test]
fn fixture_distinguishes_empty_missing_account_and_injected_errors() {
    let api = FakeDrive::default();
    for (id, exists) in [
        ("fixture-folder-empty", true),
        ("fixture-doc-1", false),
        ("missing", false),
    ] {
        let result = api.list(
            "synthetic-a",
            &DriveListQuery {
                parent_id: Some(EntryId(id.into())),
                ..Default::default()
            },
        );
        if exists {
            assert_eq!(
                result,
                Ok(DrivePage {
                    items: Vec::new(),
                    next_cursor: None
                })
            );
        } else {
            assert_eq!(result, Err(DomainError::DriveNotFound));
        }
    }
    let id = EntryId("deep-final-video".into());
    assert_eq!(
        api.detail("synthetic-b", &id),
        Err(DomainError::DriveNotFound)
    );
    let detail = api.detail("synthetic-a", &id).unwrap();
    assert_eq!(detail.location_path.first().unwrap().id, None);
    assert_eq!(detail.location_path.len(), 6);
    assert!(detail.folder_stats.is_none());
    let query = DriveListQuery::default();
    let append = FakeDrive::new(DriveScenario::AppendFailOnce);
    let tail = DriveListQuery {
        cursor: append.list("synthetic-a", &query).unwrap().next_cursor,
        ..query
    };
    assert_eq!(
        append.list("synthetic-a", &tail),
        Err(DomainError::NetworkFailed)
    );
    assert!(
        append
            .list("synthetic-a", &tail)
            .unwrap()
            .next_cursor
            .is_none()
    );
    let circular = FakeDrive::new(DriveScenario::CircularCursor);
    let second = circular.list("synthetic-a", &tail).unwrap();
    let third = circular
        .list(
            "synthetic-a",
            &DriveListQuery {
                cursor: second.next_cursor,
                ..tail.clone()
            },
        )
        .unwrap();
    assert_eq!(third.next_cursor, tail.cursor);
}

#[test]
fn starred_column_is_parsed_into_entries() {
    let api = FakeDrive::default();
    let root = api.list("synthetic-a", &DriveListQuery::default()).unwrap();
    let starred: Vec<_> = root
        .items
        .iter()
        .filter(|entry| entry.starred)
        .map(|entry| entry.id.0.as_str())
        .collect();
    assert_eq!(starred, ["fixture-doc-1"]);
}

#[test]
fn numbered_name_inserts_before_extension_and_appends_for_dotfiles() {
    let none = |_: &str| false;
    assert_eq!(
        FakeDrive::numbered_name("海边日记.mp4", true, none),
        "海边日记(1).mp4"
    );
    assert_eq!(FakeDrive::numbered_name("旧项目", false, none), "旧项目(1)");
    // ".env" has no extension: the number lands at the end.
    assert_eq!(FakeDrive::numbered_name(".env", true, none), ".env(1)");
    // Taken candidates are skipped in order.
    let taken = |name: &str| name == "海边日记(1).mp4" || name == "海边日记(2).mp4";
    assert_eq!(
        FakeDrive::numbered_name("海边日记.mp4", true, taken),
        "海边日记(3).mp4"
    );
}

#[test]
fn synthetic_drive_fixture_loads_every_row() {
    let rows: Vec<&str> = FIXTURE.lines().collect();
    let keys: std::collections::HashSet<(String, String)> = rows
        .iter()
        .map(|row| {
            let columns: Vec<&str> = row.split('\t').collect();
            (columns[0].to_owned(), columns[2].to_owned())
        })
        .collect();
    assert_eq!(keys.len(), rows.len(), "drive fixture ids must be unique");
    let tree = load_tree();
    let nodes: usize = tree.values().map(|nodes| nodes.len()).sum();
    assert_eq!(nodes, keys.len(), "every drive row must load into the tree");
}

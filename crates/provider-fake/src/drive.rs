use std::{
    cmp::Ordering,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

use mypikpak_core::drive::{DriveFuture, DriveRemote};
use mypikpak_domain::{
    drive::{
        DriveAncestor, DriveEntry, DriveEntryDetail, DriveListQuery, DrivePage, EntryCategory,
        EntryId, EntryKind, FilterCategory, FolderStats, SortDirection, SortField,
    },
    error::DomainError,
    session::AccountScope,
};

const FIXTURE: &str = include_str!("../../../specs/fixtures/drive/entries.tsv");
const DUPLICATE_FOLDER: &str = "fixture-folder-dup";
const TRAVEL_FOLDER: &str = "fixture-folder-travel";

struct Record {
    account: &'static str,
    parent: Option<&'static str>,
    entry: DriveEntry,
}

fn records() -> impl Iterator<Item = Record> {
    FIXTURE.lines().map(|line| {
        let columns: Vec<_> = line.split('\t').collect();
        let [account, parent, id, name, category, size, time] = columns[..] else {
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
        Record {
            account,
            parent: (parent != "__root__").then_some(parent),
            entry: DriveEntry {
                id: EntryId(id.into()),
                name: name.into(),
                kind: if category == EntryCategory::Folder {
                    EntryKind::Folder
                } else {
                    EntryKind::File
                },
                category,
                size_bytes: (!size.is_empty()).then(|| size.parse().expect("synthetic drive size")),
                modified_at: (!time.is_empty()).then(|| time.into()),
            },
        }
    })
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum DriveScenario {
    #[default]
    Normal,
    RootFailOnce,
    AppendFailOnce,
    DetailsFailOnce,
    DuplicateCursor,
    CircularCursor,
}

#[derive(Default)]
pub struct FakeDrive {
    scenario: DriveScenario,
    failed: AtomicBool,
    calls: AtomicUsize,
}

impl FakeDrive {
    pub fn new(scenario: DriveScenario) -> Self {
        Self {
            scenario,
            ..Self::default()
        }
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Relaxed)
    }

    fn fail_once(&self, scenario: DriveScenario) -> Result<(), DomainError> {
        if self.scenario == scenario && !self.failed.swap(true, Relaxed) {
            return Err(DomainError::NetworkFailed);
        }
        Ok(())
    }

    fn list(&self, account: &str, query: &DriveListQuery) -> Result<DrivePage, DomainError> {
        let parent = query.parent_id.as_ref().map(|id| id.0.as_str());
        if let Some(parent) = parent {
            if !records().any(|r| {
                r.account == account && r.entry.id.0 == parent && r.entry.kind == EntryKind::Folder
            }) {
                return Err(DomainError::DriveNotFound);
            }
        } else if query.cursor.is_none() {
            self.fail_once(DriveScenario::RootFailOnce)?;
        }
        if query.cursor.is_some() {
            self.fail_once(DriveScenario::AppendFailOnce)?;
        }
        let width = match parent {
            None => 8,
            Some(TRAVEL_FOLDER) => 4,
            Some(DUPLICATE_FOLDER) => 1,
            Some(_) => 8,
        };
        let mut entries: Vec<_> = records()
            .filter(|r| r.account == account && r.parent == parent)
            .map(|r| r.entry)
            .filter(|entry| match query.filter_category {
                FilterCategory::All => true,
                FilterCategory::Folder => entry.kind == EntryKind::Folder,
                FilterCategory::Video => entry.category == EntryCategory::Video,
                FilterCategory::File => entry.kind == EntryKind::File,
            })
            .collect();
        entries.sort_by(|a, b| compare_entries(a, b, query));
        let offset = query
            .cursor
            .as_ref()
            .map(|value| {
                value
                    .parse::<usize>()
                    .map_err(|_| DomainError::DriveInvalidResponse)
            })
            .transpose()?
            .unwrap_or(0);
        let end = offset
            .checked_add(width)
            .ok_or(DomainError::DriveInvalidResponse)?;
        let circular = parent.is_none() && self.scenario == DriveScenario::CircularCursor;
        let next = if circular && offset == width {
            Some(width * 2)
        } else if circular && offset == width * 2 {
            Some(width)
        } else if end < entries.len() {
            Some(end)
        } else if offset > 0
            && (parent == Some(DUPLICATE_FOLDER) || self.scenario == DriveScenario::DuplicateCursor)
        {
            Some(offset)
        } else {
            None
        };
        let repeated = if offset > 0 && self.scenario == DriveScenario::DuplicateCursor {
            entries.first().cloned()
        } else {
            None
        };
        let items = entries
            .into_iter()
            .skip(offset)
            .take(width)
            .chain(repeated)
            .collect();
        Ok(DrivePage {
            items,
            next_cursor: next.map(|index| index.to_string()),
        })
    }

    fn detail(&self, account: &str, id: &EntryId) -> Result<DriveEntryDetail, DomainError> {
        let row = records()
            .find(|r| r.account == account && r.entry.id == *id)
            .ok_or(DomainError::DriveNotFound)?;
        self.fail_once(DriveScenario::DetailsFailOnce)?;
        let mut location_path = Vec::new();
        let mut parent = row.parent;
        while let Some(id) = parent {
            let ancestor = records()
                .find(|r| r.account == account && r.entry.id.0 == id)
                .ok_or(DomainError::DriveInvalidResponse)?;
            parent = ancestor.parent;
            location_path.push(DriveAncestor {
                id: Some(ancestor.entry.id),
                name: ancestor.entry.name,
            });
        }
        location_path.push(DriveAncestor {
            id: None,
            name: "全部文件".into(),
        });
        location_path.reverse();
        let folder_stats = (row.entry.kind == EntryKind::Folder).then(|| {
            let mut stats = FolderStats {
                folder_count: 0,
                file_count: 0,
            };
            for child in
                records().filter(|r| r.account == account && r.parent == Some(id.0.as_str()))
            {
                match child.entry.kind {
                    EntryKind::Folder => stats.folder_count += 1,
                    EntryKind::File => stats.file_count += 1,
                }
            }
            stats
        });
        Ok(DriveEntryDetail {
            entry: row.entry,
            location_path,
            created_at: None,
            folder_stats,
        })
    }
}

fn compare_entries(a: &DriveEntry, b: &DriveEntry, query: &DriveListQuery) -> Ordering {
    if query.folders_first && a.kind != b.kind {
        return (b.kind == EntryKind::Folder).cmp(&(a.kind == EntryKind::Folder));
    }
    fn compare<T: Ord>(a: Option<T>, b: Option<T>, direction: SortDirection) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) if direction == SortDirection::Desc => b.cmp(&a),
            (Some(a), Some(b)) => a.cmp(&b),
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (None, None) => Ordering::Equal,
        }
    }
    let ordered = match query.sort_field {
        SortField::Name => compare(Some(&a.name), Some(&b.name), query.sort_direction),
        // All fixture timestamps use the same offset and normalized RFC 3339 precision.
        SortField::ModifiedAt => compare(
            a.modified_at.as_ref(),
            b.modified_at.as_ref(),
            query.sort_direction,
        ),
        SortField::SizeBytes => compare(a.size_bytes, b.size_bytes, query.sort_direction),
    };
    ordered.then_with(|| a.id.0.cmp(&b.id.0))
}

impl DriveRemote for FakeDrive {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move { self.list(account, query) })
    }

    fn get_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move { self.detail(account, id) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}

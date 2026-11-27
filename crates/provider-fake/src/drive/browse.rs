use std::cmp::Ordering;

use mypikpak_domain::{
    drive::{
        DriveAncestor, DriveEntry, DriveEntryDetail, DriveFacet, DriveFacetQuery, DriveListQuery,
        DrivePage, EntryCategory, EntryId, EntryKind, FilterCategory, FolderStats, SortDirection,
        SortField,
    },
    error::DomainError,
};

use super::fixtures::{DUPLICATE_FOLDER, ROOT_LABEL, TRAVEL_FOLDER};
use super::scenarios::DriveScenario;
use super::state::FakeDrive;

impl FakeDrive {
    fn entry(&self, account: &str, id: &str) -> Option<DriveEntry> {
        self.tree
            .lock()
            .unwrap()
            .get(account)
            .and_then(|nodes| nodes.get(id))
            .map(|node| node.entry.clone())
    }

    fn folder_exists(&self, account: &str, id: &str) -> bool {
        self.tree
            .lock()
            .unwrap()
            .get(account)
            .and_then(|nodes| nodes.get(id))
            .is_some_and(|node| node.entry.kind == EntryKind::Folder)
    }

    pub(super) fn list(
        &self,
        account: &str,
        query: &DriveListQuery,
    ) -> Result<DrivePage, DomainError> {
        let parent = query.parent_id.as_ref().map(|id| id.0.as_str());
        if let Some(parent) = parent {
            if !self.folder_exists(account, parent) {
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
        let mut entries: Vec<_> = self
            .tree
            .lock()
            .unwrap()
            .get(account)
            .map(|nodes| {
                nodes
                    .values()
                    .filter(|node| node.parent.as_deref() == parent)
                    .map(|node| node.entry.clone())
                    .collect()
            })
            .unwrap_or_default();
        entries.retain(|entry| match query.filter_category {
            FilterCategory::All => true,
            FilterCategory::Folder => entry.kind == EntryKind::Folder,
            FilterCategory::Video => entry.category == EntryCategory::Video,
            FilterCategory::File => entry.kind == EntryKind::File,
        });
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

    pub(super) fn facet(
        &self,
        account: &str,
        query: &DriveFacetQuery,
    ) -> Result<DrivePage, DomainError> {
        let mut entries: Vec<DriveEntry> = self
            .tree
            .lock()
            .unwrap()
            .get(account)
            .map(|nodes| {
                nodes
                    .values()
                    .filter(|node| match query.facet {
                        DriveFacet::Recent => true,
                        DriveFacet::Starred => node.entry.starred,
                    })
                    .map(|node| node.entry.clone())
                    .collect()
            })
            .unwrap_or_default();
        if self.scenario == DriveScenario::FacetEmpty {
            entries.clear();
        }
        entries.retain(|entry| match query.filter_category {
            FilterCategory::All => true,
            FilterCategory::Folder => entry.kind == EntryKind::Folder,
            FilterCategory::Video => entry.category == EntryCategory::Video,
            FilterCategory::File => entry.kind == EntryKind::File,
        });
        // Facets are canonical time-ordered lists (M7-D02); the sort controls
        // of the directory view do not re-order them.
        let order = DriveListQuery {
            parent_id: None,
            cursor: None,
            filter_category: query.filter_category,
            sort_field: SortField::ModifiedAt,
            sort_direction: SortDirection::Desc,
            folders_first: false,
        };
        entries.sort_by(|a, b| compare_entries(a, b, &order));
        let width = 8;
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
        let next = if end < entries.len() {
            Some(end)
        } else if offset > 0 && self.scenario == DriveScenario::FacetDuplicateCursor {
            Some(offset)
        } else {
            None
        };
        Ok(DrivePage {
            items: entries.into_iter().skip(offset).take(width).collect(),
            next_cursor: next.map(|index| index.to_string()),
        })
    }

    pub(super) fn detail(
        &self,
        account: &str,
        id: &EntryId,
    ) -> Result<DriveEntryDetail, DomainError> {
        let entry = self
            .entry(account, id.0.as_str())
            .ok_or(DomainError::DriveNotFound)?;
        self.fail_once(DriveScenario::DetailsFailOnce)?;
        let tree = self.tree.lock().unwrap();
        let nodes = tree.get(account).ok_or(DomainError::DriveInvalidResponse)?;
        let mut location_path = Vec::new();
        let mut parent = nodes
            .get(id.0.as_str())
            .and_then(|node| node.parent.clone());
        while let Some(id) = parent {
            let ancestor = nodes.get(&id).ok_or(DomainError::DriveInvalidResponse)?;
            parent = ancestor.parent.clone();
            location_path.push(DriveAncestor {
                id: Some(ancestor.entry.id.clone()),
                name: ancestor.entry.name.clone(),
            });
        }
        location_path.push(DriveAncestor {
            id: None,
            name: ROOT_LABEL.into(),
        });
        location_path.reverse();
        let folder_stats = (entry.kind == EntryKind::Folder).then(|| {
            let mut stats = FolderStats {
                folder_count: 0,
                file_count: 0,
                total_size_bytes: 0,
                partial: false,
            };
            let mut stack = vec![id.0.as_str()];
            let mut visited = std::collections::HashSet::from([id.0.as_str()]);
            while let Some(current_id) = stack.pop() {
                for child in nodes
                    .values()
                    .filter(|node| node.parent.as_deref() == Some(current_id))
                {
                    match child.entry.kind {
                        EntryKind::Folder => {
                            stats.folder_count += 1;
                            if visited.insert(child.entry.id.0.as_str()) {
                                stack.push(child.entry.id.0.as_str());
                            }
                        }
                        EntryKind::File => {
                            stats.file_count += 1;
                            if let Some(size) = child.entry.size_bytes {
                                stats.total_size_bytes =
                                    stats.total_size_bytes.saturating_add(size);
                            }
                        }
                    }
                }
            }
            stats
        });
        Ok(DriveEntryDetail {
            entry,
            location_path,
            created_at: None,
            folder_stats,
            add_source: None,
            source_link: None,
        })
    }
}
pub(super) fn compare_entries(a: &DriveEntry, b: &DriveEntry, query: &DriveListQuery) -> Ordering {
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

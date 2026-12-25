use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use mypikpak_core::search::ports::{SearchFuture, SearchRemote};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    error::DomainError,
    search::{
        CoverageCompleteness, CoverageSource, DriveEntrySummary, SearchCoverage, SearchFilter,
        SearchHit, SearchPage,
    },
    session::AccountScope,
};

use super::{Child, PAGE_WIDTH, ROOT_KEY, SearchTree, load_tree};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchRemoteScenario {
    #[default]
    Normal,
    Fail,
}

pub struct FakeSearchRemote {
    scenario: SearchRemoteScenario,
    tree: SearchTree,
    calls: AtomicUsize,
}

impl FakeSearchRemote {
    pub fn new(scenario: SearchRemoteScenario) -> Self {
        Self {
            scenario,
            tree: load_tree(),
            calls: AtomicUsize::new(0),
        }
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Relaxed)
    }
}

impl SearchRemote for FakeSearchRemote {
    fn query_server_files<'a>(
        &'a self,
        account: &'a AccountScope,
        keyword: &'a str,
        filter: Option<SearchFilter>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, SearchPage> {
        self.calls.fetch_add(1, Relaxed);
        let needle = keyword.to_lowercase();
        Box::pin(async move {
            if self.scenario == SearchRemoteScenario::Fail {
                return Err(DomainError::NetworkFailed);
            }
            let mut children: Vec<&Child> = self
                .tree
                .get(account)
                .map(|dirs| dirs.values().flatten().collect())
                .unwrap_or_default();
            let parents: std::collections::HashMap<_, _> = children
                .iter()
                .map(|child| (child.entry.id.0.as_str(), child.parent.as_str()))
                .collect();
            children.retain(|child| {
                child.entry.name.to_lowercase().contains(&needle)
                    && match filter {
                        None => true,
                        Some(SearchFilter::Folder) => child.entry.kind == EntryKind::Folder,
                        Some(SearchFilter::Video) => child.entry.category == EntryCategory::Video,
                        Some(SearchFilter::Audio) => child.entry.category == EntryCategory::Audio,
                        Some(SearchFilter::Image) => child.entry.category == EntryCategory::Image,
                        Some(SearchFilter::Starred) => child.entry.starred,
                        Some(SearchFilter::Shared) => child.shared,
                        Some(SearchFilter::Uploaded) => child.uploaded,
                    }
            });
            children.sort_by(|a, b| {
                b.entry
                    .modified_at
                    .clone()
                    .unwrap_or_default()
                    .cmp(&a.entry.modified_at.clone().unwrap_or_default())
                    .then_with(|| a.entry.id.0.cmp(&b.entry.id.0))
            });
            let width = cursor
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let page: Vec<SearchHit> = children
                .iter()
                .skip(width)
                .take(PAGE_WIDTH)
                .map(|child| SearchHit {
                    entry: DriveEntrySummary {
                        id: child.entry.id.0.clone(),
                        name: child.entry.name.clone(),
                        kind: child.entry.kind,
                        category: child.entry.category,
                        size_bytes: child.entry.size_bytes,
                        modified_at: child.entry.modified_at.clone(),
                        starred: child.entry.starred,
                    },
                    matched_ranges: Vec::new(),
                    location_label: if child.parent == ROOT_KEY {
                        "全部文件".into()
                    } else {
                        child.parent.clone()
                    },
                    parent_id: (child.parent != ROOT_KEY).then(|| child.parent.clone()),
                    ancestor_ids: {
                        let mut ids = Vec::new();
                        let mut cursor = child.parent.as_str();
                        while cursor != ROOT_KEY
                            && ids.len() < mypikpak_domain::limits::SEARCH_LOCATION_WALK_DEPTH_CAP
                            && !ids.iter().any(|id| id == cursor)
                        {
                            ids.push(cursor.to_owned());
                            let Some(parent) = parents.get(cursor) else {
                                break;
                            };
                            cursor = parent;
                        }
                        ids.reverse();
                        ids
                    },
                })
                .collect();
            Ok(SearchPage {
                next_cursor: (width + PAGE_WIDTH < children.len())
                    .then(|| (width + PAGE_WIDTH).to_string()),
                hits: page,
                coverage: SearchCoverage {
                    source: CoverageSource::Server,
                    completeness: CoverageCompleteness::Complete,
                    reason: None,
                },
                sort_applied: true,
            })
        })
    }
}

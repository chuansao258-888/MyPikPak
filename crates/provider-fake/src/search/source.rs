use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::search::{
    LIST_ALL_PAGE_SIZE,
    ports::{
        AllPage, ChildPage, IndexedChild, ListedEntry, SearchClock, SearchFuture, SearchIndexSource,
    },
};
use mypikpak_core::sync;
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
};

use super::{Child, PAGE_WIDTH, ROOT_KEY, SearchTree, load_tree, sort_children};

/// Deterministic bulk directory used by the coverage-limit scenario; sized to
/// cross the core index entry bound (200 000, fake determinism: fixture-driven,
/// no wall clock, no randomness).
pub use crate::limits::PARTIAL_LIMIT_CHILDREN;
const DEFAULT_SYNC_TIME: &str = "2026-11-24T00:00:00Z";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchScenario {
    #[default]
    Normal,
    /// Every page is slow so building/cancel/account-switch states are observable.
    BuildSlow,
    /// First directory page fails once with a network error.
    BuildFail,
    /// Root keeps re-issuing the same cursor (never activate a corrupt generation).
    DuplicateCursor,
    /// One directory crosses the entry bound; the generation completes as partial.
    PartialLimit,
    /// Deterministic exact duplicate group for the developer preview scenario.
    DuplicateGroups,
}

impl SearchScenario {
    pub fn parse(value: &str) -> Self {
        match value {
            "search-build-slow" | "search-cancel" | "search-account-switch" => Self::BuildSlow,
            "search-build-fail" => Self::BuildFail,
            "search-duplicate-cursor" => Self::DuplicateCursor,
            "search-partial-limit" => Self::PartialLimit,
            "duplicates" | "search-duplicates" => Self::DuplicateGroups,
            _ => Self::Normal,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ChangeRecord {
    pub account: String,
    pub sync_time: String,
    pub item: ListedEntry,
}

pub struct FakeSearchSource {
    scenario: SearchScenario,
    tree: SearchTree,
    calls: AtomicUsize,
    list_all_calls: AtomicUsize,
    changes_calls: AtomicUsize,
    failed: AtomicUsize,
    clock: Option<Arc<dyn SearchClock>>,
    list_all_enabled: bool,
    initial_sync_time: Mutex<String>,
    change_log: Mutex<Vec<ChangeRecord>>,
    changes_errors: Mutex<VecDeque<DomainError>>,
}

impl Default for FakeSearchSource {
    fn default() -> Self {
        Self::new(SearchScenario::Normal, None)
    }
}

impl FakeSearchSource {
    pub fn for_drive_tree(drive: &crate::drive::Tree, clock: Arc<dyn SearchClock>) -> Self {
        let mut source = Self::new(SearchScenario::Normal, Some(clock));
        source.tree.clear();
        for (account, nodes) in drive {
            let directories = source.tree.entry(account.clone()).or_default();
            for node in nodes.values() {
                let parent = node.parent.as_deref().unwrap_or(ROOT_KEY);
                directories.entry(parent.into()).or_default().push(Child {
                    entry: node.entry.clone(),
                    parent: parent.into(),
                    shared: false,
                    uploaded: false,
                });
            }
        }
        source
    }

    pub fn new(scenario: SearchScenario, clock: Option<Arc<dyn SearchClock>>) -> Self {
        let mut tree = load_tree();
        if scenario == SearchScenario::DuplicateGroups {
            for (id, name) in [
                ("duplicate-a", "重复视频 A.mp4"),
                ("duplicate-b", "重复视频 B.mp4"),
            ] {
                tree.entry("synthetic-a".into())
                    .or_default()
                    .entry(ROOT_KEY.into())
                    .or_default()
                    .push(Child {
                        entry: DriveEntry {
                            width: None,
                            height: None,
                            id: EntryId(id.into()),
                            name: name.into(),
                            kind: EntryKind::File,
                            category: EntryCategory::Video,
                            size_bytes: Some(8_388_608),
                            content_hash: Some("preview-gcid-duplicate".into()),
                            modified_at: Some("2026-12-01T00:00:00Z".into()),
                            created_at: Some("2026-11-30T00:00:00Z".into()),
                            starred: false,
                        },
                        parent: ROOT_KEY.into(),
                        shared: false,
                        uploaded: false,
                    });
            }
        }
        Self {
            scenario,
            tree,
            calls: AtomicUsize::new(0),
            list_all_calls: AtomicUsize::new(0),
            changes_calls: AtomicUsize::new(0),
            failed: AtomicUsize::new(0),
            clock,
            list_all_enabled: true,
            initial_sync_time: Mutex::new(DEFAULT_SYNC_TIME.to_owned()),
            change_log: Mutex::default(),
            changes_errors: Mutex::default(),
        }
    }

    pub fn with_list_all_unsupported(mut self) -> Self {
        self.list_all_enabled = false;
        self
    }

    pub fn set_sync_time(&self, sync_time: impl Into<String>) {
        *sync::lock(&self.initial_sync_time) = sync_time.into();
    }

    pub fn push_change(
        &self,
        account: impl Into<String>,
        sync_time: impl Into<String>,
        item: ListedEntry,
    ) {
        sync::lock(&self.change_log).push(ChangeRecord {
            account: account.into(),
            sync_time: sync_time.into(),
            item,
        });
    }

    pub fn push_changes_error(&self, error: DomainError) {
        sync::lock(&self.changes_errors).push_back(error);
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Relaxed)
    }

    pub fn list_all_calls(&self) -> usize {
        self.list_all_calls.load(Relaxed)
    }

    pub fn changes_calls(&self) -> usize {
        self.changes_calls.load(Relaxed)
    }

    fn bulk_child(index: usize) -> Child {
        Child {
            entry: DriveEntry {
                width: None,
                height: None,
                id: EntryId(format!("bulk-entry-{index:06}")),
                name: format!("批量文件-{index:06}.bin"),
                kind: EntryKind::File,
                category: EntryCategory::Other,
                size_bytes: Some(1),
                content_hash: None,
                modified_at: Some(format!("2026-01-01T00:00:{:02}Z", index % 60)),
                created_at: Some(format!("2026-01-01T00:00:{:02}Z", index % 60)),
                starred: false,
            },
            parent: ROOT_KEY.into(),
            shared: false,
            uploaded: false,
        }
    }

    fn page_from_base(
        base: Vec<Child>,
        include_bulk: bool,
        offset: usize,
        width: usize,
    ) -> (Vec<Child>, Option<String>) {
        let base_len = base.len();
        let total = base_len
            + if include_bulk {
                PARTIAL_LIMIT_CHILDREN
            } else {
                0
            };
        let end = (offset + width).min(total);
        let mut items = Vec::with_capacity(end.saturating_sub(offset));
        if offset < base_len {
            let take_base = (end.min(base_len)).saturating_sub(offset);
            items.extend(base.into_iter().skip(offset).take(take_base));
        }
        if include_bulk && end > base_len {
            let bulk_start = offset.saturating_sub(base_len);
            let bulk_end = end - base_len;
            for index in bulk_start..bulk_end {
                items.push(Self::bulk_child(index));
            }
        }
        let next = (end < total).then(|| end.to_string());
        (items, next)
    }

    fn all_children(&self, account: &str) -> Vec<Child> {
        let mut children: Vec<Child> = self
            .tree
            .get(account)
            .map(|dirs| dirs.values().flatten().cloned().collect())
            .unwrap_or_default();
        sort_children(&mut children);
        children
    }

    fn page(&self, account: &str, parent: Option<&EntryId>, cursor: Option<&str>) -> ChildPage {
        let key = parent.map(|id| id.0.as_str()).unwrap_or(ROOT_KEY);
        let mut children: Vec<Child> = self
            .tree
            .get(account)
            .and_then(|dirs| dirs.get(key))
            .cloned()
            .unwrap_or_default();
        sort_children(&mut children);
        let offset = cursor
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let include_bulk = self.scenario == SearchScenario::PartialLimit && key == ROOT_KEY;
        let (items, mut next_cursor) =
            Self::page_from_base(children, include_bulk, offset, PAGE_WIDTH);
        if next_cursor.is_some() && self.scenario == SearchScenario::DuplicateCursor {
            next_cursor = Some(offset.to_string());
        }
        ChildPage {
            items: items
                .into_iter()
                .map(|child| IndexedChild {
                    created_at: child.entry.modified_at.clone(),
                    entry: child.entry,
                    shared: child.shared,
                    uploaded: child.uploaded,
                })
                .collect(),
            next_cursor,
        }
    }
}

impl SearchIndexSource for FakeSearchSource {
    fn list_children<'a>(
        &'a self,
        scope: &'a AccountScope,
        parent: Option<&'a EntryId>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            if self.scenario == SearchScenario::BuildFail && self.failed.fetch_add(1, Relaxed) == 0
            {
                return Err(DomainError::NetworkFailed);
            }
            if self.scenario == SearchScenario::BuildSlow
                && let Some(clock) = self.clock.as_ref()
            {
                clock.sleep(crate::limits::SLOW_BUILD_PAGE_DELAY_MS).await;
            }
            Ok(self.page(scope, parent, cursor))
        })
    }

    fn list_all<'a>(
        &'a self,
        scope: &'a AccountScope,
        page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        if !self.list_all_enabled {
            return Box::pin(async { Err(DomainError::UnsupportedCapability) });
        }
        self.list_all_calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            if self.scenario == SearchScenario::BuildFail && self.failed.fetch_add(1, Relaxed) == 0
            {
                return Err(DomainError::NetworkFailed);
            }
            if self.scenario == SearchScenario::BuildSlow
                && let Some(clock) = self.clock.as_ref()
            {
                clock.sleep(crate::limits::SLOW_BUILD_PAGE_DELAY_MS).await;
            }
            let children = self.all_children(scope);
            let offset = page_token
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let include_bulk = self.scenario == SearchScenario::PartialLimit;
            let (items, mut next_token) =
                Self::page_from_base(children, include_bulk, offset, LIST_ALL_PAGE_SIZE);
            if next_token.is_some() && self.scenario == SearchScenario::DuplicateCursor {
                next_token = Some(offset.to_string());
            }
            let sync_time = sync::lock(&self.initial_sync_time).clone();
            Ok(AllPage {
                items: items
                    .into_iter()
                    .map(|child| ListedEntry {
                        created_at: child.entry.modified_at.clone(),
                        entry: child.entry,
                        parent_id: (child.parent != ROOT_KEY).then_some(EntryId(child.parent)),
                        shared: child.shared,
                        uploaded: child.uploaded,
                        trashed: false,
                    })
                    .collect(),
                next_token,
                sync_time: Some(sync_time),
                skipped_entries: 0,
            })
        })
    }

    fn list_changes_since<'a>(
        &'a self,
        scope: &'a AccountScope,
        sync_time: &'a str,
        page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        self.changes_calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            if let Some(error) = sync::lock(&self.changes_errors).pop_front() {
                return Err(error);
            }
            let log = sync::lock(&self.change_log);
            let matching: Vec<ChangeRecord> = log
                .iter()
                .filter(|record| record.account == *scope && record.sync_time.as_str() > sync_time)
                .cloned()
                .collect();
            drop(log);

            let offset = page_token
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let end = offset + LIST_ALL_PAGE_SIZE;
            let next_token = (end < matching.len()).then(|| end.to_string());
            let next_sync_time = matching
                .iter()
                .map(|record| record.sync_time.as_str())
                .max()
                .unwrap_or(sync_time)
                .to_owned();
            Ok(AllPage {
                items: matching
                    .into_iter()
                    .skip(offset)
                    .take(LIST_ALL_PAGE_SIZE)
                    .map(|record| record.item)
                    .collect(),
                next_token,
                sync_time: Some(next_sync_time),
                skipped_entries: 0,
            })
        })
    }

    fn supports_shared(&self) -> bool {
        true
    }

    fn supports_uploaded(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn first_page(source: &FakeSearchSource, cursor: Option<&str>) -> ChildPage {
        let account = "synthetic-a".to_owned();
        source.list_children(&account, None, cursor).await.unwrap()
    }

    #[tokio::test]
    async fn fixture_tree_paginates_newest_first() {
        let source = FakeSearchSource::default();
        let first = first_page(&source, None).await;
        let ids: Vec<_> = first.items.iter().map(|c| c.entry.id.0.as_str()).collect();
        assert_eq!(
            ids,
            [
                "s-folder-photos",
                "s-file-percent",
                "s-file-underscore",
                "s-file-backslash",
                "s-file-latin",
                "s-sea-photo"
            ]
        );
        let second = first_page(&source, first.next_cursor.as_deref()).await;
        assert!(second.next_cursor.is_none());
        let ids: Vec<_> = second.items.iter().map(|c| c.entry.id.0.as_str()).collect();
        assert_eq!(ids, ["s-sea-video", "s-audio-track", "s-null-meta"]);
        assert_eq!(source.calls(), 2);
    }

    #[tokio::test]
    async fn scenarios_are_deterministic_and_call_driven() {
        let duplicate = FakeSearchSource::new(SearchScenario::DuplicateCursor, None);
        let first = first_page(&duplicate, None).await;
        let second = first_page(&duplicate, first.next_cursor.as_deref()).await;
        assert_eq!(second.next_cursor, first.next_cursor);

        let partial = FakeSearchSource::new(SearchScenario::PartialLimit, None);
        let account = "synthetic-a".to_owned();
        let mut seen = 0usize;
        let mut cursor: Option<String> = None;
        loop {
            let page = partial.list_all(&account, cursor.as_deref()).await.unwrap();
            seen += page.items.len();
            let Some(next) = page.next_token else { break };
            cursor = Some(next);
        }
        assert!(seen > PARTIAL_LIMIT_CHILDREN);

        let fail = FakeSearchSource::new(SearchScenario::BuildFail, None);
        assert_eq!(
            fail.list_children(&account, None, None).await,
            Err(DomainError::NetworkFailed)
        );
        assert!(fail.list_children(&account, None, None).await.is_ok());
    }

    #[tokio::test]
    async fn duplicate_groups_scenario_supplies_exact_hash_pair() {
        let source = FakeSearchSource::new(SearchScenario::DuplicateGroups, None);
        let page = source.list_all(&"synthetic-a".into(), None).await.unwrap();
        let pair: Vec<_> = page
            .items
            .iter()
            .filter(|item| item.entry.id.0.starts_with("duplicate-"))
            .collect();
        assert_eq!(pair.len(), 2);
        assert!(
            pair.iter()
                .all(|item| item.entry.content_hash.as_deref() == Some("preview-gcid-duplicate"))
        );
        assert!(
            pair.iter()
                .all(|item| item.entry.size_bytes == Some(8_388_608))
        );
    }

    #[test]
    fn synthetic_search_fixture_loads_every_row() {
        let tree = load_tree();
        let nodes: usize = tree
            .values()
            .map(|by_parent| by_parent.values().map(Vec::len).sum::<usize>())
            .sum();
        let rows = crate::search::TREE
            .lines()
            .filter(|line| !line.starts_with('#'))
            .count();
        assert_eq!(nodes, rows, "every search tree row must load");
    }
}

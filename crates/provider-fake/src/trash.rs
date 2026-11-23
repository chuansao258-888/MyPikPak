use std::{
    cmp::Ordering,
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::trash::{TrashFuture, TrashRemote};
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, EntryCategory, EntryId, EntryKind, FilterCategory,
        MutationOutcome, SortDirection,
    },
    error::DomainError,
    session::AccountScope,
    trash::{EmptyOutcome, RestoreOutcome, TrashEntry, TrashListQuery, TrashPage},
};
use tokio::sync::oneshot;

use crate::drive::{FakeDrive, Node, Tree, WriteGate, load_tree, subtree_ids};

const FIXTURE: &str = include_str!("../../../specs/fixtures/trash/items.tsv");
const ROOT_LABEL: &str = "全部文件";
const DELETED_TIME: &str = "2026-11-23T09:30:00+08:00";
const CREATED_TIME: &str = "2026-11-23T10:00:00+08:00";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum TrashScenario {
    #[default]
    Normal,
    TrashTwoPagesSeven,
    TrashRestoreParentMissing,
    TrashScopeMutatesDuringConfirm,
    TrashDeletePartialFail,
    TrashEmptyTimeout,
    TrashLateResponse,
}

fn load_items() -> HashMap<String, Vec<TrashEntry>> {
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
            panic!("invalid synthetic trash record");
        };
        let kind = match kind {
            "folder" => EntryKind::Folder,
            "file" => EntryKind::File,
            _ => panic!("invalid synthetic trash kind"),
        };
        let category = match category {
            "folder" => EntryCategory::Folder,
            "video" => EntryCategory::Video,
            "image" => EntryCategory::Image,
            "audio" => EntryCategory::Audio,
            "doc" => EntryCategory::Doc,
            "archive" => EntryCategory::Archive,
            "other" => EntryCategory::Other,
            _ => panic!("invalid synthetic trash category"),
        };
        items.entry(account.into()).or_default().push(TrashEntry {
            id: EntryId(id.into()),
            name: name.into(),
            kind,
            category,
            size_bytes: (!size.is_empty()).then(|| size.parse().expect("synthetic trash size")),
            deleted_at: (!deleted_at.is_empty()).then(|| deleted_at.into()),
            original_parent_id: (original_parent != "__root__")
                .then(|| EntryId(original_parent.into())),
            original_path_label: path_label.into(),
            retention_label: None,
        });
    }
    items
}

type RemovedSubtrees = HashMap<(String, EntryId), Vec<Node>>;

pub struct FakeTrash {
    scenario: TrashScenario,
    items: std::sync::Arc<Mutex<HashMap<String, Vec<TrashEntry>>>>,
    tree: std::sync::Arc<Mutex<Tree>>,
    removed: Mutex<RemovedSubtrees>,
    calls: AtomicUsize,
    timeout_once: AtomicBool,
    scope_mutated_once: AtomicBool,
    parent_missing_once: AtomicBool,
    late_gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
}

impl Default for FakeTrash {
    fn default() -> Self {
        Self {
            scenario: TrashScenario::Normal,
            items: std::sync::Arc::new(Mutex::new(load_items())),
            tree: std::sync::Arc::new(Mutex::new(load_tree())),
            removed: Mutex::default(),
            calls: AtomicUsize::new(0),
            timeout_once: AtomicBool::new(false),
            scope_mutated_once: AtomicBool::new(false),
            parent_missing_once: AtomicBool::new(false),
            late_gate: Mutex::new(None),
        }
    }
}

impl FakeTrash {
    pub fn new(scenario: TrashScenario) -> Self {
        Self {
            scenario,
            ..Self::default()
        }
    }

    pub fn with_tree(tree: std::sync::Arc<Mutex<Tree>>, scenario: TrashScenario) -> Self {
        Self {
            scenario,
            tree,
            ..Self::default()
        }
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Relaxed)
    }

    pub fn arm_write_gate(&self) -> WriteGate {
        let (entered, observed) = oneshot::channel();
        let (release, resumed) = oneshot::channel();
        *self.late_gate.lock().unwrap() = Some((entered, resumed));
        WriteGate {
            entered: observed,
            release,
        }
    }

    fn partial_fail(&self, index: usize) -> bool {
        self.scenario == TrashScenario::TrashDeletePartialFail && index % 2 == 1
    }

    async fn late_prologue(&self) -> Result<(), DomainError> {
        let gate = if self.scenario == TrashScenario::TrashLateResponse {
            self.late_gate.lock().unwrap().take()
        } else {
            None
        };
        if let Some((entered, resumed)) = gate {
            let _ = entered.send(());
            let _ = resumed.await;
        }
        Ok(())
    }

    fn list(&self, account: &str, query: &TrashListQuery) -> Result<TrashPage, DomainError> {
        let width = if self.scenario == TrashScenario::TrashTwoPagesSeven {
            4
        } else {
            8
        };
        let mut entries = self
            .items
            .lock()
            .unwrap()
            .get(account)
            .cloned()
            .unwrap_or_default();
        entries.retain(|entry| match query.filter_category {
            FilterCategory::All => true,
            FilterCategory::Folder => entry.kind == EntryKind::Folder,
            FilterCategory::Video => entry.category == EntryCategory::Video,
            FilterCategory::File => entry.kind == EntryKind::File,
        });
        entries.sort_by(|a, b| compare_trash(a, b, query.sort_direction));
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
        let next = (end < entries.len()).then_some(end);
        Ok(TrashPage {
            items: entries.into_iter().skip(offset).take(width).collect(),
            next_cursor: next.map(|index| index.to_string()),
        })
    }

    fn move_to_trash(
        &self,
        account: &str,
        ids: &[EntryId],
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let mut tree = self.tree.lock().unwrap();
        let mut items = self.items.lock().unwrap();
        let mut removed = self.removed.lock().unwrap();
        let results = ids
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let Some(nodes) = tree.get_mut(account) else {
                    return Ok(item_failed(id, "drive_not_found"));
                };
                let Some(node) = nodes.get(id.0.as_str()).cloned() else {
                    return Ok(item_failed(id, "drive_not_found"));
                };
                if self.partial_fail(index) {
                    return Ok(item_failed(id, "network_failed"));
                }
                let path_label = path_label(nodes, node.parent.as_deref());
                let entry_id = node.entry.id.clone();
                let name = node.entry.name.clone();
                let kind = node.entry.kind;
                let category = node.entry.category;
                let size_bytes = node.entry.size_bytes;
                let original_parent = node.parent.clone();
                let subtree = subtree_ids(nodes, &id.0)
                    .into_iter()
                    .filter_map(|id| nodes.remove(&id))
                    .collect();
                removed.insert((account.into(), id.clone()), subtree);
                items.entry(account.into()).or_default().push(TrashEntry {
                    id: entry_id.clone(),
                    name: name.clone(),
                    kind,
                    category,
                    size_bytes,
                    deleted_at: Some(DELETED_TIME.into()),
                    original_parent_id: original_parent.map(EntryId),
                    original_path_label: path_label,
                    retention_label: None,
                });
                Ok(item_succeeded(&entry_id, &name, None))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(results)
    }

    fn restore_entries(
        &self,
        account: &str,
        ids: &[EntryId],
        target: Option<&EntryId>,
    ) -> Result<RestoreOutcome, DomainError> {
        if self.scenario == TrashScenario::TrashRestoreParentMissing
            && target.is_none()
            && !self.parent_missing_once.swap(true, Relaxed)
        {
            return Ok(RestoreOutcome::OriginalParentMissing {
                missing_ids: ids.to_vec(),
                original_path_label: self
                    .first_label(account, ids)
                    .unwrap_or_else(|| ROOT_LABEL.into()),
            });
        }
        let mut tree = self.tree.lock().unwrap();
        let mut items = self.items.lock().unwrap();
        let mut removed = self.removed.lock().unwrap();
        let target_id = target.map(|id| id.0.as_str());
        if let Some(id) = target_id {
            let exists = tree
                .get(account)
                .and_then(|nodes| nodes.get(id))
                .is_some_and(|node| node.entry.kind == EntryKind::Folder);
            if !exists {
                return Err(DomainError::DriveNotFound);
            }
        }
        if target_id.is_none() {
            let missing: Vec<EntryId> = ids
                .iter()
                .filter(|id| {
                    items
                        .get(account)
                        .and_then(|list| list.iter().find(|item| &item.id == *id))
                        .is_some_and(|item| {
                            item.original_parent_id.as_ref().is_some_and(|parent| {
                                !tree
                                    .get(account)
                                    .and_then(|nodes| nodes.get(parent.0.as_str()))
                                    .is_some_and(|node| node.entry.kind == EntryKind::Folder)
                            })
                        })
                })
                .cloned()
                .collect();
            if !missing.is_empty() {
                let original_path_label = items
                    .get(account)
                    .and_then(|entries| entries.iter().find(|entry| entry.id == missing[0]))
                    .map(|entry| entry.original_path_label.clone())
                    .unwrap_or_else(|| ROOT_LABEL.into());
                return Ok(RestoreOutcome::OriginalParentMissing {
                    original_path_label,
                    missing_ids: missing,
                });
            }
        }
        let results = ids
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let Some(list) = items.get_mut(account) else {
                    return Ok(item_failed(id, "trash_not_found"));
                };
                let Some(position) = list.iter().position(|item| &item.id == id) else {
                    return Ok(item_failed(id, "trash_not_found"));
                };
                if self.partial_fail(index) {
                    return Ok(item_failed(id, "network_failed"));
                }
                let item = list.remove(position);
                let destination = target_id.map(str::to_owned).or_else(|| {
                    item.original_parent_id
                        .as_ref()
                        .map(|parent| parent.0.clone())
                });
                let taken = FakeDrive::siblings_of(tree.get(account), destination.as_deref());
                let final_name = if taken
                    .iter()
                    .any(|(sibling, kind)| *kind == item.kind && sibling == &item.name)
                {
                    Some(FakeDrive::numbered_name(
                        &item.name,
                        item.kind == EntryKind::File,
                        |candidate| {
                            taken.iter().any(|(sibling, sibling_kind)| {
                                *sibling_kind == item.kind && sibling == candidate
                            })
                        },
                    ))
                } else {
                    None
                };
                let name = final_name.clone().unwrap_or_else(|| item.name.clone());
                let entry_id = item.id.clone();
                let nodes = tree.entry(account.into()).or_default();
                let saved = removed.remove(&(account.into(), entry_id.clone()));
                let mut saved = saved.unwrap_or_default().into_iter();
                let mut entry = saved.next().map(|node| node.entry).unwrap_or(DriveEntry {
                    id: item.id,
                    name: name.clone(),
                    kind: item.kind,
                    category: item.category,
                    size_bytes: item.size_bytes,
                    modified_at: Some(CREATED_TIME.into()),
                    starred: false,
                });
                entry.name = name.clone();
                nodes.insert(
                    entry_id.0.clone(),
                    Node {
                        entry,
                        parent: destination,
                    },
                );
                for node in saved {
                    nodes.insert(node.entry.id.0.clone(), node);
                }
                Ok(item_succeeded(&entry_id, &name, final_name))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(RestoreOutcome::Restored(results))
    }

    fn delete_permanently(
        &self,
        account: &str,
        ids: &[EntryId],
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let mut items = self.items.lock().unwrap();
        let mut removed = self.removed.lock().unwrap();
        let results = ids
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let Some(list) = items.get_mut(account) else {
                    return Ok(item_failed(id, "trash_not_found"));
                };
                let Some(position) = list.iter().position(|item| &item.id == id) else {
                    return Ok(item_failed(id, "trash_not_found"));
                };
                if self.partial_fail(index) {
                    return Ok(item_failed(id, "network_failed"));
                }
                let item = list.remove(position);
                removed.remove(&(account.into(), id.clone()));
                Ok(item_succeeded(&item.id, &item.name, None))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(results)
    }

    fn empty_trash(&self, account: &str) -> Result<EmptyOutcome, DomainError> {
        if self.scenario == TrashScenario::TrashScopeMutatesDuringConfirm
            && !self.scope_mutated_once.swap(true, Relaxed)
        {
            let mut items = self.items.lock().unwrap();
            let entries = items.entry(account.to_owned()).or_default();
            if let Some(mut added) = entries.first().cloned() {
                added.id = EntryId("trash-scope-new".into());
                added.name = "新增回收站项".into();
                entries.push(added);
            }
            return Err(DomainError::ConfirmationInvalidated);
        }
        let mut items = self.items.lock().unwrap();
        let count = items.get(account).map(|list| list.len()).unwrap_or(0) as u64;
        items.remove(account);
        self.removed
            .lock()
            .unwrap()
            .retain(|(owner, _), _| owner != account);
        if self.scenario == TrashScenario::TrashEmptyTimeout
            && !self.timeout_once.swap(true, Relaxed)
        {
            return Err(DomainError::MutationUnknown);
        }
        Ok(EmptyOutcome {
            deleted_total_count: count,
        })
    }

    fn first_label(&self, account: &str, ids: &[EntryId]) -> Option<String> {
        let items = self.items.lock().unwrap();
        ids.iter().find_map(|id| {
            items
                .get(account)
                .and_then(|list| list.iter().find(|item| &item.id == id))
                .map(|item| item.original_path_label.clone())
        })
    }
}

fn compare_trash(a: &TrashEntry, b: &TrashEntry, direction: SortDirection) -> Ordering {
    let ordered = match (a.deleted_at.as_ref(), b.deleted_at.as_ref()) {
        (Some(a), Some(b)) if direction == SortDirection::Desc => b.cmp(a),
        (Some(a), Some(b)) => a.cmp(b),
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (None, None) => Ordering::Equal,
    };
    ordered.then_with(|| a.id.0.cmp(&b.id.0))
}

fn path_label(nodes: &HashMap<String, Node>, parent: Option<&str>) -> String {
    let mut parts = Vec::new();
    let mut current = parent.map(str::to_owned);
    while let Some(id) = current {
        let Some(node) = nodes.get(&id) else { break };
        current = node.parent.clone();
        parts.push(node.entry.name.clone());
    }
    parts.reverse();
    parts.insert(0, ROOT_LABEL.into());
    parts.join("/")
}

fn item_succeeded(entry_id: &EntryId, name: &str, final_name: Option<String>) -> BatchItemResult {
    BatchItemResult {
        entry_id: entry_id.clone(),
        name: name.into(),
        outcome: MutationOutcome::Succeeded,
        final_name,
        code: None,
        receipt: None,
    }
}

fn item_failed(id: &EntryId, code: &str) -> BatchItemResult {
    BatchItemResult {
        entry_id: id.clone(),
        name: String::new(),
        outcome: MutationOutcome::Failed,
        final_name: None,
        code: Some(code.into()),
        receipt: None,
    }
}

impl TrashRemote for FakeTrash {
    fn move_to_trash<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            self.late_prologue().await?;
            self.move_to_trash(account, ids)
        })
    }

    fn list_trash<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a TrashListQuery,
    ) -> TrashFuture<'a, TrashPage> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move { self.list(account, query) })
    }

    fn restore_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> TrashFuture<'a, RestoreOutcome> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            self.late_prologue().await?;
            self.restore_entries(account, ids, target)
        })
    }

    fn delete_permanently<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            self.late_prologue().await?;
            self.delete_permanently(account, ids)
        })
    }

    fn empty_trash<'a>(&'a self, account: &'a AccountScope) -> TrashFuture<'a, EmptyOutcome> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            self.late_prologue().await?;
            self.empty_trash(account)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trashed_subtree_is_hidden_and_restore_preserves_original_children() {
        let account = "synthetic-a";
        let api = FakeTrash::default();
        let source = EntryId("fixture-folder-travel".into());
        let selection = std::slice::from_ref(&source);
        api.move_to_trash(account, selection).unwrap();
        assert!(!api.tree.lock().unwrap()[account].contains_key("sub-img-1"));
        assert!(matches!(
            api.restore_entries(account, selection, None).unwrap(),
            RestoreOutcome::Restored(_)
        ));
        let tree = api.tree.lock().unwrap();
        assert_eq!(
            tree[account]["sub-img-1"].parent.as_deref(),
            Some("travel-folder-sub")
        );
        assert!(tree[account]["travel-img-1"].entry.starred);
        drop(tree);
        api.move_to_trash(account, selection).unwrap();
        api.delete_permanently(account, selection).unwrap();
        assert!(api.removed.lock().unwrap().is_empty());
    }

    fn pages(api: &FakeTrash, account: &str) -> Vec<TrashEntry> {
        let mut all = Vec::new();
        let mut query = TrashListQuery::default();
        loop {
            let page = api.list(account, &query).unwrap();
            all.extend(page.items);
            match page.next_cursor {
                Some(cursor) => query.cursor = Some(cursor),
                None => return all,
            }
        }
    }

    #[test]
    fn two_pages_seven_scenario_splits_four_plus_three() {
        let api = FakeTrash::new(TrashScenario::TrashTwoPagesSeven);
        let query = TrashListQuery::default();
        let first = api.list("synthetic-a", &query).unwrap();
        assert_eq!(first.items.len(), 4);
        let second = api
            .list(
                "synthetic-a",
                &TrashListQuery {
                    cursor: first.next_cursor,
                    ..TrashListQuery::default()
                },
            )
            .unwrap();
        assert_eq!(second.items.len(), 3);
        assert_eq!(second.next_cursor, None);
        assert_eq!(pages(&api, "synthetic-a").len(), 7);
    }

    #[test]
    fn fixture_lists_filter_sorts_and_isolates_accounts() {
        let api = FakeTrash::default();
        let all = pages(&api, "synthetic-a");
        assert_eq!(all.len(), 7);
        assert!(
            all.windows(2)
                .all(|pair| pair[0].deleted_at >= pair[1].deleted_at)
        );
        let folders = api
            .list(
                "synthetic-a",
                &TrashListQuery {
                    filter_category: FilterCategory::Folder,
                    ..TrashListQuery::default()
                },
            )
            .unwrap();
        assert_eq!(folders.items.len(), 1);
        assert_eq!(folders.items[0].id.0, "trash-folder-1");
        assert_eq!(pages(&api, "synthetic-b").len(), 1);
        let null = all
            .iter()
            .find(|item| item.id.0 == "trash-other-null")
            .unwrap();
        assert!(null.size_bytes.is_none() && null.deleted_at.is_none());
    }

    #[test]
    fn move_to_trash_removes_from_drive_and_appears_in_trash() {
        let api = FakeTrash::default();
        let id = EntryId("fixture-doc-1".into());
        let results = api
            .move_to_trash("synthetic-a", std::slice::from_ref(&id))
            .unwrap();
        assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
        assert!(
            api.list("synthetic-a", &TrashListQuery::default())
                .unwrap()
                .items
                .len()
                == 8
        );
        let tree = api.tree.lock().unwrap();
        assert!(!tree["synthetic-a"].contains_key("fixture-doc-1"));
        drop(tree);
        let missing = api.move_to_trash("synthetic-a", &[id]).unwrap();
        assert_eq!(missing[0].code.as_deref(), Some("drive_not_found"));
    }

    #[test]
    fn restore_parent_missing_scenario_reports_missing_without_partial_writes() {
        let api = FakeTrash::new(TrashScenario::TrashRestoreParentMissing);
        let outcome = api
            .restore_entries(
                "synthetic-a",
                &[
                    EntryId("trash-video-1".into()),
                    EntryId("trash-doc-1".into()),
                ],
                None,
            )
            .unwrap();
        let RestoreOutcome::OriginalParentMissing {
            missing_ids,
            original_path_label,
        } = outcome
        else {
            panic!("expected original parent missing");
        };
        assert_eq!(missing_ids.len(), 2);
        assert_eq!(original_path_label, "全部文件/旅行照片");
        assert_eq!(pages(&api, "synthetic-a").len(), 7);
        let second = api
            .restore_entries("synthetic-a", &[EntryId("trash-doc-1".into())], None)
            .unwrap();
        assert!(matches!(second, RestoreOutcome::Restored(_)));
    }

    #[test]
    fn delete_partial_fail_and_empty_timeout_apply_deterministically() {
        let partial = FakeTrash::new(TrashScenario::TrashDeletePartialFail);
        let results = partial
            .delete_permanently(
                "synthetic-a",
                &[
                    EntryId("trash-doc-1".into()),
                    EntryId("trash-image-1".into()),
                ],
            )
            .unwrap();
        assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
        assert_eq!(results[1].outcome, MutationOutcome::Failed);
        assert_eq!(results[1].code.as_deref(), Some("network_failed"));
        assert_eq!(pages(&partial, "synthetic-a").len(), 6);

        let timeout = FakeTrash::new(TrashScenario::TrashEmptyTimeout);
        assert_eq!(
            timeout.empty_trash("synthetic-a"),
            Err(DomainError::MutationUnknown)
        );
        assert!(pages(&timeout, "synthetic-a").is_empty());
    }

    #[test]
    fn scope_change_scenario_rejects_first_empty_without_applying() {
        let api = FakeTrash::new(TrashScenario::TrashScopeMutatesDuringConfirm);
        assert_eq!(
            api.empty_trash("synthetic-a"),
            Err(DomainError::ConfirmationInvalidated)
        );
        assert_eq!(pages(&api, "synthetic-a").len(), 8);
        assert_eq!(
            api.empty_trash("synthetic-a").unwrap().deleted_total_count,
            8
        );
    }
}

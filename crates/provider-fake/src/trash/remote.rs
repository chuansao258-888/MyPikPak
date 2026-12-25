use std::{collections::HashMap, sync::atomic::Ordering::Relaxed};

use mypikpak_core::sync;
use mypikpak_core::trash::{TrashFuture, TrashRemote};
use mypikpak_domain::{
    drive::{BatchItemResult, DriveEntry, EntryId, EntryKind, EntryPhase, MutationOutcome},
    error::DomainError,
    session::AccountScope,
    trash::{EmptyOutcome, RestoreOutcome, TrashEntry, TrashListQuery, TrashPage},
};

use crate::drive::{FakeDrive, Node, require_folder, subtree_ids};
use crate::rows::matches_filter_category;

use super::fixtures::{CREATED_TIME, DELETED_TIME, ROOT_LABEL};
use super::scenarios::TrashScenario;
use super::state::FakeTrash;

impl FakeTrash {
    fn partial_fail(&self, index: usize) -> bool {
        self.scenario == TrashScenario::TrashDeletePartialFail && index % 2 == 1
    }

    async fn late_prologue(&self) -> Result<(), DomainError> {
        let gate = if self.scenario == TrashScenario::TrashLateResponse {
            sync::lock(&self.late_gate).take()
        } else {
            None
        };
        if let Some((entered, resumed)) = gate {
            let _ = entered.send(());
            let _ = resumed.await;
        }
        Ok(())
    }

    pub(super) fn list(
        &self,
        account: &str,
        query: &TrashListQuery,
    ) -> Result<TrashPage, DomainError> {
        let width = if self.scenario == TrashScenario::TrashTwoPagesSeven {
            4
        } else {
            8
        };
        let mut entries = sync::lock(&self.items)
            .get(account)
            .cloned()
            .unwrap_or_default();
        entries.retain(|entry| {
            matches_filter_category(query.filter_category, entry.kind, entry.category)
        });
        entries.sort_by(|a, b| mypikpak_domain::trash::compare_trash(a, b, query.sort_direction));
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

    pub(super) fn move_to_trash(
        &self,
        account: &str,
        ids: &[EntryId],
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let mut tree = sync::lock(&self.tree);
        let mut items = sync::lock(&self.items);
        let mut removed = sync::lock(&self.removed);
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
                    purge_at: Some(DELETED_TIME.into()),
                    original_parent_id: original_parent.map(EntryId),
                    original_path_label: path_label,
                    retention_label: None,
                });
                Ok(item_succeeded(&entry_id, &name, None))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(results)
    }

    pub(super) fn restore_entries(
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
        let mut tree = sync::lock(&self.tree);
        let mut items = sync::lock(&self.items);
        let mut removed = sync::lock(&self.removed);
        let target_id = target.map(|id| id.0.as_str());
        require_folder(&tree, account, target_id)?;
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
                    width: None,
                    height: None,
                    id: item.id,
                    name: name.clone(),
                    kind: item.kind,
                    category: item.category,
                    size_bytes: item.size_bytes,
                    content_hash: None,
                    modified_at: Some(CREATED_TIME.into()),
                    created_at: Some(CREATED_TIME.into()),
                    starred: false,
                });
                entry.name = name.clone();
                nodes.insert(
                    entry_id.0.clone(),
                    Node {
                        entry,
                        parent: destination,
                        pending: false,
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

    pub(super) fn delete_permanently(
        &self,
        account: &str,
        ids: &[EntryId],
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let mut tree = sync::lock(&self.tree);
        let mut items = sync::lock(&self.items);
        let mut removed = sync::lock(&self.removed);
        let results = ids
            .iter()
            .enumerate()
            .map(|(index, id)| {
                if let Some(position) = items
                    .get(account)
                    .and_then(|list| list.iter().position(|item| &item.id == id))
                {
                    if self.partial_fail(index) {
                        return Ok(item_failed(id, "network_failed"));
                    }
                    let Some(list) = items.get_mut(account) else {
                        return Ok(item_failed(id, "trash_not_found"));
                    };
                    let item = list.remove(position);
                    removed.remove(&(account.into(), id.clone()));
                    return Ok(item_succeeded(&item.id, &item.name, None));
                }
                // LC-35: an unfinished upload placeholder is a drive entry, not
                // a trash item; a permanent delete by its id removes it.
                let Some(nodes) = tree.get_mut(account) else {
                    return Ok(item_failed(id, "trash_not_found"));
                };
                if !nodes.contains_key(id.0.as_str()) {
                    return Ok(item_failed(id, "trash_not_found"));
                }
                if self.partial_fail(index) {
                    return Ok(item_failed(id, "network_failed"));
                }
                let subtree = subtree_ids(nodes, &id.0);
                let node = nodes
                    .remove(id.0.as_str())
                    .ok_or(DomainError::DriveNotFound)?;
                for child in subtree.into_iter().skip(1) {
                    nodes.remove(&child);
                }
                Ok(item_succeeded(id, &node.entry.name, None))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(results)
    }

    pub(super) fn empty_trash(&self, account: &str) -> Result<EmptyOutcome, DomainError> {
        if self.scenario == TrashScenario::TrashScopeMutatesDuringConfirm
            && !self.scope_mutated_once.swap(true, Relaxed)
        {
            let mut items = sync::lock(&self.items);
            let entries = items.entry(account.to_owned()).or_default();
            if let Some(mut added) = entries.first().cloned() {
                added.id = EntryId("trash-scope-new".into());
                added.name = "新增回收站项".into();
                entries.push(added);
            }
            return Err(DomainError::ConfirmationInvalidated);
        }
        let mut items = sync::lock(&self.items);
        let count = items.get(account).map(|list| list.len()).unwrap_or(0) as u64;
        items.remove(account);
        sync::lock(&self.removed).retain(|(owner, _), _| owner != account);
        if self.scenario == TrashScenario::TrashEmptyTimeout
            && !self.timeout_once.swap(true, Relaxed)
        {
            return Err(DomainError::MutationUnknown);
        }
        Ok(EmptyOutcome {
            deleted_total_count: Some(count),
        })
    }

    fn first_label(&self, account: &str, ids: &[EntryId]) -> Option<String> {
        let items = sync::lock(&self.items);
        ids.iter().find_map(|id| {
            items
                .get(account)
                .and_then(|list| list.iter().find(|item| &item.id == id))
                .map(|item| item.original_path_label.clone())
        })
    }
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

    // reuse-ignore: TrashRemote port implementation; each backend answers entry_phase from its own storage
    fn entry_phase<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> TrashFuture<'a, EntryPhase> {
        Box::pin(async move {
            self.calls.fetch_add(1, Relaxed);
            let tree = sync::lock(&self.tree);
            Ok(
                match tree.get(account).and_then(|nodes| nodes.get(id.0.as_str())) {
                    Some(node) if node.pending => EntryPhase::Pending,
                    Some(_) => EntryPhase::Complete,
                    None => EntryPhase::Missing,
                },
            )
        })
    }
}

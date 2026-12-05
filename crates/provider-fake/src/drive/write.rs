use std::{collections::HashMap, sync::atomic::Ordering::Relaxed};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, EntryCategory, EntryId, EntryKind, FolderCreateOutcome,
        MutationOutcome, RenameOutcome,
    },
    error::DomainError,
};

use super::fixtures::{CREATED_TIME, Node, subtree_ids};
use super::scenarios::DriveScenario;
use super::state::FakeDrive;

impl FakeDrive {
    pub(crate) fn siblings_of(
        nodes: Option<&HashMap<String, Node>>,
        parent: Option<&str>,
    ) -> Vec<(String, EntryKind)> {
        nodes
            .map(|nodes| {
                nodes
                    .values()
                    .filter(|node| node.parent.as_deref() == parent)
                    .map(|node| (node.entry.name.clone(), node.entry.kind))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn numbered_name(name: &str, is_file: bool, taken: impl Fn(&str) -> bool) -> String {
        for n in 1.. {
            let candidate = if is_file {
                match name.rfind('.').filter(|&dot| dot > 0) {
                    Some(dot) => format!("{}({}){}", &name[..dot], n, &name[dot..]),
                    None => format!("{}({})", name, n),
                }
            } else {
                format!("{}({})", name, n)
            };
            if !taken(&candidate) {
                return candidate;
            }
        }
        unreachable!("synthetic name numbering exhausted")
    }

    fn fresh_id(&self, prefix: &str) -> EntryId {
        EntryId(format!(
            "synthetic-{prefix}-{}",
            self.seq.fetch_add(1, Relaxed)
        ))
    }

    pub(super) fn create_folder(
        &self,
        account: &str,
        parent: Option<&EntryId>,
        name: &str,
    ) -> Result<FolderCreateOutcome, DomainError> {
        let mut tree = self.tree.lock().unwrap();
        let parent_id = parent.map(|id| id.0.as_str());
        if let Some(id) = parent_id {
            let exists = tree
                .get(account)
                .and_then(|nodes| nodes.get(id))
                .is_some_and(|node| node.entry.kind == EntryKind::Folder);
            if !exists {
                return Err(DomainError::DriveNotFound);
            }
        }
        let forced = self.scenario == DriveScenario::WriteNameConflict
            && !self.name_conflict_once.swap(true, Relaxed);
        let siblings = Self::siblings_of(tree.get(account), parent_id);
        let conflict = forced
            || siblings
                .iter()
                .any(|(sibling, kind)| *kind == EntryKind::Folder && sibling == name);
        if conflict {
            let suggested = Self::numbered_name(name, false, |candidate| {
                siblings
                    .iter()
                    .any(|(sibling, kind)| *kind == EntryKind::Folder && sibling == candidate)
            });
            return Ok(FolderCreateOutcome::NameConflict {
                suggested_name: suggested,
            });
        }
        let entry = DriveEntry {
            width: None,
            height: None,
            id: self.fresh_id("created"),
            name: name.into(),
            kind: EntryKind::Folder,
            category: EntryCategory::Folder,
            size_bytes: None,
            content_hash: None,
            modified_at: Some(CREATED_TIME.into()),
            created_at: Some(CREATED_TIME.into()),
            starred: false,
        };
        let node = Node {
            entry: entry.clone(),
            parent: parent_id.map(str::to_owned),
        };
        tree.entry(account.into())
            .or_default()
            .insert(entry.id.0.clone(), node);
        Ok(FolderCreateOutcome::Created(entry))
    }

    pub(super) fn rename_entry(
        &self,
        account: &str,
        id: &EntryId,
        new_name: &str,
    ) -> Result<RenameOutcome, DomainError> {
        let mut tree = self.tree.lock().unwrap();
        let parent = tree
            .get(account)
            .and_then(|nodes| nodes.get(id.0.as_str()))
            .map(|node| node.parent.clone())
            .ok_or(DomainError::DriveNotFound)?;
        let forced = self.scenario == DriveScenario::WriteNameConflict
            && !self.name_conflict_once.swap(true, Relaxed);
        let siblings = Self::siblings_of(tree.get(account), parent.as_deref());
        let node = tree
            .get_mut(account)
            .and_then(|nodes| nodes.get_mut(id.0.as_str()))
            .ok_or(DomainError::DriveNotFound)?;
        if node.entry.name == new_name {
            return Ok(RenameOutcome::Renamed(node.entry.clone()));
        }
        let conflict = forced
            || siblings
                .iter()
                .any(|(sibling, kind)| *kind == node.entry.kind && sibling == new_name);
        if conflict {
            let kind = node.entry.kind;
            let suggested = Self::numbered_name(new_name, kind == EntryKind::File, |candidate| {
                siblings
                    .iter()
                    .any(|(sibling, sibling_kind)| *sibling_kind == kind && sibling == candidate)
            });
            return Ok(RenameOutcome::NameConflict {
                suggested_name: suggested,
            });
        }
        node.entry.name = new_name.into();
        Ok(RenameOutcome::Renamed(node.entry.clone()))
    }

    pub(super) fn set_starred(
        &self,
        account: &str,
        ids: &[EntryId],
        starred: bool,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let mut tree = self.tree.lock().unwrap();
        Ok(ids
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let Some(node) = tree
                    .get_mut(account)
                    .and_then(|nodes| nodes.get_mut(id.0.as_str()))
                else {
                    return Self::item_failed(id, "drive_not_found");
                };
                if self.partial_fail(index) {
                    return Self::item_failed(id, "network_failed");
                }
                node.entry.starred = starred;
                Self::item_succeeded(&node.entry, None)
            })
            .collect())
    }

    pub(super) fn move_entries(
        &self,
        account: &str,
        ids: &[EntryId],
        target: Option<&EntryId>,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        if self.scenario == DriveScenario::WriteParentVanished
            && !self.vanished_once.swap(true, Relaxed)
        {
            return Err(DomainError::DriveNotFound);
        }
        let mut tree = self.tree.lock().unwrap();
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
        let mut taken = Self::siblings_of(tree.get(account), target_id);
        let results =
            ids.iter()
                .enumerate()
                .map(|(index, id)| {
                    let nodes = tree.get_mut(account).ok_or(DomainError::DriveNotFound)?;
                    let Some(node) = nodes.get_mut(id.0.as_str()) else {
                        return Ok(Self::item_failed(id, "drive_not_found"));
                    };
                    if self.partial_fail(index) {
                        return Ok(Self::item_failed(id, "network_failed"));
                    }
                    if node.parent.as_deref() == target_id {
                        return Ok(Self::item_succeeded(&node.entry, None));
                    }
                    let final_name = if taken.iter().any(|(sibling, kind)| {
                        *kind == node.entry.kind && sibling == &node.entry.name
                    }) {
                        let kind = node.entry.kind;
                        let name = Self::numbered_name(
                            &node.entry.name,
                            kind == EntryKind::File,
                            |candidate| {
                                taken.iter().any(|(sibling, sibling_kind)| {
                                    *sibling_kind == kind && sibling == candidate
                                })
                            },
                        );
                        Some(name)
                    } else {
                        None
                    };
                    if let Some(name) = &final_name {
                        node.entry.name = name.clone();
                    }
                    taken.push((node.entry.name.clone(), node.entry.kind));
                    node.parent = target_id.map(str::to_owned);
                    Ok(Self::item_succeeded(&node.entry, final_name))
                })
                .collect::<Result<Vec<_>, _>>()?;
        Ok(results)
    }

    pub(super) fn copy_entries(
        &self,
        account: &str,
        ids: &[EntryId],
        target: Option<&EntryId>,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let mut tree = self.tree.lock().unwrap();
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
        let mut taken = Self::siblings_of(tree.get(account), target_id);
        let results = ids
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let nodes = tree.get_mut(account).ok_or(DomainError::DriveNotFound)?;
                let Some(source) = nodes.get(id.0.as_str()).cloned() else {
                    return Ok(Self::item_failed(id, "drive_not_found"));
                };
                if self.partial_fail(index) {
                    return Ok(Self::item_failed(id, "network_failed"));
                }
                let mut entry = source.entry;
                let subtree = subtree_ids(nodes, &id.0);
                let copied_ids: HashMap<_, _> = subtree
                    .iter()
                    .map(|id| (id.clone(), self.fresh_id("copy")))
                    .collect();
                entry.id = copied_ids[&id.0].clone();
                let final_name = if taken
                    .iter()
                    .any(|(sibling, kind)| *kind == entry.kind && sibling == &entry.name)
                {
                    let kind = entry.kind;
                    let name =
                        Self::numbered_name(&entry.name, kind == EntryKind::File, |candidate| {
                            taken.iter().any(|(sibling, sibling_kind)| {
                                *sibling_kind == kind && sibling == candidate
                            })
                        });
                    Some(name)
                } else {
                    None
                };
                if let Some(name) = &final_name {
                    entry.name = name.clone();
                }
                taken.push((entry.name.clone(), entry.kind));
                for child in subtree.into_iter().skip(1) {
                    let mut node = nodes[&child].clone();
                    node.parent = node
                        .parent
                        .as_ref()
                        .map(|parent| copied_ids[parent].0.clone());
                    node.entry.id = copied_ids[&child].clone();
                    nodes.insert(node.entry.id.0.clone(), node);
                }
                nodes.insert(
                    entry.id.0.clone(),
                    Node {
                        entry: entry.clone(),
                        parent: target_id.map(str::to_owned),
                    },
                );
                let mut result = Self::item_succeeded(&entry, final_name);
                result.entry_id = id.clone();
                result.name = nodes[&id.0].entry.name.clone();
                Ok(result)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(results)
    }

    fn partial_fail(&self, index: usize) -> bool {
        self.scenario == DriveScenario::WritePartialFail && index % 2 == 1
    }

    fn item_succeeded(entry: &DriveEntry, final_name: Option<String>) -> BatchItemResult {
        BatchItemResult {
            entry_id: entry.id.clone(),
            name: entry.name.clone(),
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
}

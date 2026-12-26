use std::collections::{HashMap, HashSet};

use mypikpak_domain::{
    drive::{DriveFacet, EntryId},
    session::AccountScope,
};
use tokio::sync::mpsc;

pub(super) struct DriveChangeSubscriber {
    sender: mpsc::Sender<DriveChange>,
    pending: Vec<DriveChange>,
}

use super::{
    SearchService,
    ports::{IndexPatch, IndexedEntry, IndexedRow, SearchIndexStore},
};

use crate::limits::DRIVE_CHANGE_CHANNEL_CAPACITY;

/// Minimal local-index invalidation. Deliberately contains no row metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveChange {
    pub account_scope: AccountScope,
    pub parents: Vec<Option<EntryId>>,
    pub facets: Vec<DriveFacet>,
}

impl SearchService {
    pub fn subscribe_drive_changes(&self) -> mpsc::Receiver<DriveChange> {
        let (sender, receiver) = mpsc::channel(DRIVE_CHANGE_CHANNEL_CAPACITY);
        crate::shared::sync::lock(&self.state)
            .drive_change_subscribers
            .push(DriveChangeSubscriber {
                sender,
                pending: Vec::new(),
            });
        receiver
    }

    pub(super) fn drive_change_for_patches(
        &self,
        account: &AccountScope,
        patches: &[IndexPatch],
    ) -> Option<DriveChange> {
        let store = self.store.as_ref()?;
        let mut parents = HashSet::new();
        let mut facets = HashSet::new();
        let now_ms = self.clock.now_ms();
        for patch in patches {
            match patch {
                IndexPatch::ReconcileParent { parent_id, entries } => {
                    let old = store.children(account, parent_id.as_deref()).ok()?;
                    let mut old_by_id: std::collections::HashMap<_, _> = old
                        .into_iter()
                        .map(|row| (row.entry_id.clone(), row))
                        .collect();
                    let mut changed = false;
                    for entry in entries {
                        let previous = old_by_id.remove(&entry.entry_id);
                        if previous
                            .as_ref()
                            .is_none_or(|row| indexed_differs(row, entry))
                        {
                            changed = true;
                            mark_facets(&mut facets, previous.as_ref(), Some(entry), now_ms);
                        }
                    }
                    for previous in old_by_id.values() {
                        changed = true;
                        mark_facets(&mut facets, Some(previous), None, now_ms);
                    }
                    if changed {
                        parents.insert(parent_id.clone());
                    }
                }
                IndexPatch::Upsert(entry) => {
                    let previous = store.entry(account, &entry.entry_id).ok()?;
                    if previous
                        .as_ref()
                        .is_none_or(|row| indexed_differs(row, entry))
                    {
                        if let Some(row) = previous.as_ref() {
                            parents.insert(row.parent_id.clone());
                        }
                        parents.insert(entry.parent_id.clone());
                        mark_facets(&mut facets, previous.as_ref(), Some(entry), now_ms);
                    }
                }
                IndexPatch::Delete(entry_id) => {
                    let previous = store.entry(account, entry_id).ok()?;
                    if let Some(row) = previous.as_ref() {
                        parents.insert(row.parent_id.clone());
                        mark_facets(&mut facets, Some(row), None, now_ms);
                    }
                }
                IndexPatch::Rename {
                    entry_id,
                    display_name,
                    folded_name,
                    modified_at_ms,
                } => {
                    let previous = store.entry(account, entry_id).ok()?;
                    if let Some(row) = previous.as_ref().filter(|row| {
                        row.display_name != *display_name
                            || row.folded_name != *folded_name
                            || modified_at_ms.is_some_and(|value| row.modified_at_ms != Some(value))
                    }) {
                        parents.insert(row.parent_id.clone());
                        mark_existing_facets(&mut facets, row, now_ms);
                    }
                }
                IndexPatch::SetStarred { entry_id, starred } => {
                    let previous = store.entry(account, entry_id).ok()?;
                    if let Some(row) = previous.as_ref().filter(|row| row.starred != *starred) {
                        parents.insert(row.parent_id.clone());
                        facets.insert(DriveFacet::Starred);
                        mark_recent(&mut facets, row.created_at_ms, now_ms);
                    }
                }
                IndexPatch::SetCreatedAt {
                    entry_id,
                    created_at_ms,
                } => {
                    let previous = store.entry(account, entry_id).ok()?;
                    if let Some(row) = previous
                        .as_ref()
                        .filter(|row| row.created_at_ms != Some(*created_at_ms))
                    {
                        parents.insert(row.parent_id.clone());
                        mark_recent(&mut facets, row.created_at_ms, now_ms);
                        mark_recent(&mut facets, Some(*created_at_ms), now_ms);
                    }
                }
                IndexPatch::Move {
                    entry_id,
                    parent_id,
                    display_name,
                    folded_name,
                } => {
                    let previous = store.entry(account, entry_id).ok()?;
                    if let Some(row) = previous.as_ref().filter(|row| {
                        row.parent_id != *parent_id
                            || display_name
                                .as_ref()
                                .is_some_and(|name| row.display_name != *name)
                            || folded_name
                                .as_ref()
                                .is_some_and(|name| row.folded_name != *name)
                    }) {
                        parents.insert(row.parent_id.clone());
                        parents.insert(parent_id.clone());
                        mark_existing_facets(&mut facets, row, now_ms);
                    }
                }
            }
        }
        if parents.is_empty() && facets.is_empty() {
            return None;
        }
        let mut parents: Vec<_> = parents.into_iter().map(|id| id.map(EntryId)).collect();
        parents.sort_by(|a, b| a.as_ref().map(|id| &id.0).cmp(&b.as_ref().map(|id| &id.0)));
        let mut facets: Vec<_> = facets.into_iter().collect();
        facets.sort_by_key(|facet| match facet {
            DriveFacet::Recent => 0,
            DriveFacet::Starred => 1,
        });
        Some(DriveChange {
            account_scope: account.clone(),
            parents,
            facets,
        })
    }

    pub(super) fn publish_drive_change(&self, change: DriveChange) {
        let mut subscribers = crate::shared::sync::lock(&self.state);
        publish_to_subscribers(&mut subscribers.drive_change_subscribers, change);
    }
}

fn publish_to_subscribers(subscribers: &mut Vec<DriveChangeSubscriber>, change: DriveChange) {
    subscribers.retain_mut(|subscriber| {
        let outgoing = subscriber.take_pending_for(&change.account_scope, &change);
        match subscriber.sender.try_send(outgoing) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(change)) => {
                subscriber.merge_pending(change);
                true
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    });
}

impl DriveChangeSubscriber {
    fn take_pending_for(
        &mut self,
        account_scope: &AccountScope,
        change: &DriveChange,
    ) -> DriveChange {
        self.pending
            .iter()
            .position(|pending| &pending.account_scope == account_scope)
            .map(|index| merge_drive_changes(self.pending.remove(index), change.clone()))
            .unwrap_or_else(|| change.clone())
    }

    fn merge_pending(&mut self, change: DriveChange) {
        if let Some(pending) = self
            .pending
            .iter_mut()
            .find(|pending| pending.account_scope == change.account_scope)
        {
            *pending = merge_drive_changes(pending.clone(), change);
        } else {
            self.pending.push(change);
        }
    }
}

pub(super) fn merge_drive_changes(mut older: DriveChange, newer: DriveChange) -> DriveChange {
    debug_assert_eq!(older.account_scope, newer.account_scope);
    older.parents.extend(newer.parents);
    older
        .parents
        .sort_by(|a, b| a.as_ref().map(|id| &id.0).cmp(&b.as_ref().map(|id| &id.0)));
    older.parents.dedup();
    older.facets.extend(newer.facets);
    older.facets.sort_by_key(|facet| match facet {
        DriveFacet::Recent => 0,
        DriveFacet::Starred => 1,
    });
    older.facets.dedup();
    older
}

/// BRW-B19d: true when the crawled child-id set differs from the stored one
/// (an entry appeared in or vanished from the folder's children). In-place
/// field updates are not structural; moves always change both id sets.
pub(super) fn reconcile_children_structural(
    stored: &[IndexedRow],
    entries: &[IndexedEntry],
) -> bool {
    let crawled: HashSet<&str> = entries
        .iter()
        .map(|entry| entry.entry_id.as_str())
        .collect();
    stored.len() != crawled.len()
        || stored
            .iter()
            .any(|row| !crawled.contains(row.entry_id.as_str()))
}

/// LIB-B68: true when the crawl keeps every stored child and each further row
/// is unknown to the index, so nothing moved here from another folder.
pub(super) fn only_new_rows(
    store: &dyn SearchIndexStore,
    account: &AccountScope,
    stored: &[IndexedRow],
    entries: &[IndexedEntry],
) -> bool {
    let known: HashSet<&str> = stored.iter().map(|row| row.entry_id.as_str()).collect();
    let added: Vec<String> = entries
        .iter()
        .filter(|entry| !known.contains(entry.entry_id.as_str()))
        .map(|entry| entry.entry_id.clone())
        .collect();
    stored.len() + added.len() == entries.len()
        && store
            .entries_by_ids(account, &added)
            .is_ok_and(|rows| rows.is_empty())
}

/// BRW-B19d (PR-3): the `ReconcileParent` diff over an already-read stored
/// children list. `reconcile_folder` feeds ONE `store.children` result to
/// both this and `reconcile_children_structural` (no second query path); the
/// patch loop below keeps its own read for the other `apply_changes` callers.
pub(super) fn reconcile_drive_change(
    account: &AccountScope,
    parent_id: &Option<String>,
    stored: &[IndexedRow],
    entries: &[IndexedEntry],
    now_ms: i64,
) -> Option<DriveChange> {
    let mut old_by_id: HashMap<String, &IndexedRow> = stored
        .iter()
        .map(|row| (row.entry_id.clone(), row))
        .collect();
    let mut facets = HashSet::new();
    let mut changed = false;
    for entry in entries {
        let previous = old_by_id.remove(&entry.entry_id);
        if previous.is_none_or(|row| indexed_differs(row, entry)) {
            changed = true;
            mark_facets(&mut facets, previous, Some(entry), now_ms);
        }
    }
    for previous in old_by_id.values() {
        changed = true;
        mark_facets(&mut facets, Some(previous), None, now_ms);
    }
    if !changed {
        return None;
    }
    let mut facets: Vec<_> = facets.into_iter().collect();
    facets.sort_by_key(|facet| match facet {
        DriveFacet::Recent => 0,
        DriveFacet::Starred => 1,
    });
    Some(DriveChange {
        account_scope: account.clone(),
        parents: vec![parent_id.clone().map(EntryId)],
        facets,
    })
}

fn indexed_differs(row: &IndexedRow, entry: &IndexedEntry) -> bool {
    row.parent_id != entry.parent_id
        || row.display_name != entry.display_name
        || row.folded_name != entry.folded_name
        || row.entry_kind != entry.entry_kind
        || row.category != entry.category
        || row.width != entry.width
        || row.height != entry.height
        || row.size_bytes != entry.size_bytes
        || row.content_hash != entry.content_hash
        || row.modified_at_ms != entry.modified_at_ms
        || row.created_at_ms != entry.created_at_ms
        || row.starred != entry.starred
}

fn mark_facets(
    facets: &mut HashSet<DriveFacet>,
    old: Option<&IndexedRow>,
    new: Option<&IndexedEntry>,
    now_ms: i64,
) {
    if old.is_some_and(|row| row.starred) || new.is_some_and(|row| row.starred) {
        facets.insert(DriveFacet::Starred);
    }
    mark_recent(facets, old.and_then(|row| row.created_at_ms), now_ms);
    mark_recent(facets, new.and_then(|row| row.created_at_ms), now_ms);
}

fn mark_existing_facets(facets: &mut HashSet<DriveFacet>, row: &IndexedRow, now_ms: i64) {
    if row.starred {
        facets.insert(DriveFacet::Starred);
    }
    mark_recent(facets, row.created_at_ms, now_ms);
}

fn mark_recent(facets: &mut HashSet<DriveFacet>, created_at_ms: Option<i64>, now_ms: i64) {
    if created_at_ms.is_some_and(|created| created >= now_ms.saturating_sub(30 * 86_400 * 1_000)) {
        facets.insert(DriveFacet::Recent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(parent: &str, facet: DriveFacet) -> DriveChange {
        DriveChange {
            account_scope: "account".into(),
            parents: vec![Some(EntryId(parent.into()))],
            facets: vec![facet],
        }
    }

    #[test]
    fn brw_b12_full_subscriber_keeps_receiving_a_merged_change() {
        let (sender, mut receiver) = mpsc::channel(1);
        let mut subscribers = vec![DriveChangeSubscriber {
            sender,
            pending: Vec::new(),
        }];
        publish_to_subscribers(
            &mut subscribers,
            change("already-queued", DriveFacet::Recent),
        );
        publish_to_subscribers(&mut subscribers, change("parent-a", DriveFacet::Recent));
        publish_to_subscribers(&mut subscribers, change("parent-b", DriveFacet::Starred));
        assert_eq!(subscribers.len(), 1, "a full receiver stays subscribed");

        assert_eq!(
            receiver.try_recv().unwrap().parents[0],
            Some(EntryId("already-queued".into()))
        );
        publish_to_subscribers(&mut subscribers, change("parent-c", DriveFacet::Recent));
        let delivered = receiver.try_recv().expect("merged pending change");
        assert_eq!(
            delivered.parents,
            vec![
                Some(EntryId("parent-a".into())),
                Some(EntryId("parent-b".into())),
                Some(EntryId("parent-c".into())),
            ]
        );
        assert_eq!(
            delivered.facets,
            vec![DriveFacet::Recent, DriveFacet::Starred]
        );
    }

    #[test]
    fn brw_b12_closed_subscriber_is_pruned() {
        let (sender, receiver) = mpsc::channel(1);
        drop(receiver);
        let mut subscribers = vec![DriveChangeSubscriber {
            sender,
            pending: Vec::new(),
        }];
        publish_to_subscribers(&mut subscribers, change("parent", DriveFacet::Recent));
        assert!(subscribers.is_empty());
    }
}

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::drive::{DriveFuture, DriveRemote};
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveAncestor, DriveEntry, DriveEntryDetail, DriveFacet, DriveFacetQuery,
        DriveListQuery, DrivePage, EntryCategory, EntryId, EntryKind, FilterCategory,
        FolderCreateOutcome, FolderStats, MutationOutcome, RenameOutcome, SortDirection, SortField,
    },
    error::DomainError,
    session::AccountScope,
};
use tokio::sync::oneshot;

const FIXTURE: &str = include_str!("../../../specs/fixtures/drive/entries.tsv");
const DUPLICATE_FOLDER: &str = "fixture-folder-dup";
const TRAVEL_FOLDER: &str = "fixture-folder-travel";
const ROOT_LABEL: &str = "全部文件";
const CREATED_TIME: &str = "2026-11-23T10:00:00+08:00";

#[derive(Clone, Debug)]
pub struct Node {
    pub(crate) entry: DriveEntry,
    pub(crate) parent: Option<String>,
}

pub type Tree = HashMap<String, HashMap<String, Node>>;

// Children are ordered by ID so synthetic copy IDs remain deterministic.
pub(crate) fn subtree_ids(nodes: &HashMap<String, Node>, root: &str) -> Vec<String> {
    let mut ordered = vec![root.to_owned()];
    let mut seen = HashSet::from([root.to_owned()]);
    let mut cursor = 0;
    while cursor < ordered.len() {
        let mut children: Vec<_> = nodes
            .iter()
            .filter(|(id, node)| {
                node.parent.as_ref() == ordered.get(cursor) && seen.insert((*id).clone())
            })
            .map(|(id, _)| id.clone())
            .collect();
        children.sort_unstable();
        ordered.extend(children);
        cursor += 1;
    }
    ordered
}

pub(crate) fn load_tree() -> Tree {
    let mut tree: Tree = HashMap::new();
    for line in FIXTURE.lines() {
        let columns: Vec<_> = line.split('\t').collect();
        let [account, parent, id, name, category, size, time, starred] = columns[..] else {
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
        tree.entry(account.into()).or_default().insert(
            id.into(),
            Node {
                entry: DriveEntry {
                    id: EntryId(id.into()),
                    name: name.into(),
                    kind: if category == EntryCategory::Folder {
                        EntryKind::Folder
                    } else {
                        EntryKind::File
                    },
                    category,
                    size_bytes: (!size.is_empty())
                        .then(|| size.parse().expect("synthetic drive size")),
                    modified_at: (!time.is_empty()).then(|| time.into()),
                    starred: starred == "1",
                },
                parent: (parent != "__root__").then(|| parent.into()),
            },
        );
    }
    tree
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
    WriteNameConflict,
    WritePartialFail,
    WriteTimeoutUnknown,
    WriteTimeoutLost,
    WriteLateResponse,
    WriteParentVanished,
    FacetEmpty,
    FacetDuplicateCursor,
}

pub struct WriteGate {
    pub entered: oneshot::Receiver<()>,
    pub release: oneshot::Sender<()>,
}

#[derive(Default, PartialEq, Eq)]
enum TimeoutOnce {
    #[default]
    Inactive,
    Applied,
    Lost,
}

pub struct FakeDrive {
    scenario: DriveScenario,
    failed: AtomicBool,
    calls: AtomicUsize,
    tree: std::sync::Arc<Mutex<Tree>>,
    seq: AtomicUsize,
    write_gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    name_conflict_once: AtomicBool,
    timeout_once: AtomicBool,
    vanished_once: AtomicBool,
}

impl Default for FakeDrive {
    fn default() -> Self {
        Self {
            scenario: DriveScenario::Normal,
            failed: AtomicBool::new(false),
            calls: AtomicUsize::new(0),
            tree: std::sync::Arc::new(Mutex::new(load_tree())),
            seq: AtomicUsize::new(0),
            write_gate: Mutex::new(None),
            name_conflict_once: AtomicBool::new(false),
            timeout_once: AtomicBool::new(false),
            vanished_once: AtomicBool::new(false),
        }
    }
}

impl FakeDrive {
    pub fn new(scenario: DriveScenario) -> Self {
        Self {
            scenario,
            tree: std::sync::Arc::new(Mutex::new(load_tree())),
            ..Self::default()
        }
    }

    pub fn new_shared_tree() -> std::sync::Arc<Mutex<Tree>> {
        std::sync::Arc::new(Mutex::new(load_tree()))
    }

    pub fn with_tree(tree: std::sync::Arc<Mutex<Tree>>, scenario: DriveScenario) -> Self {
        Self {
            scenario,
            tree,
            ..Self::default()
        }
    }

    pub fn tree(&self) -> &std::sync::Arc<Mutex<Tree>> {
        &self.tree
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Relaxed)
    }

    pub fn arm_write_gate(&self) -> WriteGate {
        let (entered, observed) = oneshot::channel();
        let (release, resumed) = oneshot::channel();
        *self.write_gate.lock().unwrap() = Some((entered, resumed));
        WriteGate {
            entered: observed,
            release,
        }
    }

    fn fail_once(&self, scenario: DriveScenario) -> Result<(), DomainError> {
        if self.scenario == scenario && !self.failed.swap(true, Relaxed) {
            return Err(DomainError::NetworkFailed);
        }
        Ok(())
    }

    async fn write_prologue(&self) -> Result<TimeoutOnce, DomainError> {
        let gate = if self.scenario == DriveScenario::WriteLateResponse {
            self.write_gate.lock().unwrap().take()
        } else {
            None
        };
        if let Some((entered, resumed)) = gate {
            let _ = entered.send(());
            let _ = resumed.await;
        }
        let timeout = match self.scenario {
            DriveScenario::WriteTimeoutUnknown if !self.timeout_once.swap(true, Relaxed) => {
                TimeoutOnce::Applied
            }
            DriveScenario::WriteTimeoutLost if !self.timeout_once.swap(true, Relaxed) => {
                TimeoutOnce::Lost
            }
            _ => TimeoutOnce::Inactive,
        };
        if timeout == TimeoutOnce::Lost {
            return Err(DomainError::MutationUnknown);
        }
        Ok(timeout)
    }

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

    fn create_folder(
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
            id: self.fresh_id("created"),
            name: name.into(),
            kind: EntryKind::Folder,
            category: EntryCategory::Folder,
            size_bytes: None,
            modified_at: Some(CREATED_TIME.into()),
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

    fn rename_entry(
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

    fn set_starred(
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

    fn move_entries(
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

    fn copy_entries(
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

    fn list(&self, account: &str, query: &DriveListQuery) -> Result<DrivePage, DomainError> {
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

    fn facet(&self, account: &str, query: &DriveFacetQuery) -> Result<DrivePage, DomainError> {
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

    fn detail(&self, account: &str, id: &EntryId) -> Result<DriveEntryDetail, DomainError> {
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
            };
            for child in nodes
                .values()
                .filter(|node| node.parent.as_deref() == Some(id.0.as_str()))
            {
                match child.entry.kind {
                    EntryKind::Folder => stats.folder_count += 1,
                    EntryKind::File => stats.file_count += 1,
                }
            }
            stats
        });
        Ok(DriveEntryDetail {
            entry,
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

    fn list_facet<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveFacetQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move { self.facet(account, query) })
    }

    fn get_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move { self.detail(account, id) })
    }

    fn create_folder<'a>(
        &'a self,
        account: &'a AccountScope,
        parent: Option<&'a EntryId>,
        name: &'a str,
    ) -> DriveFuture<'a, FolderCreateOutcome> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            let timeout = self.write_prologue().await?;
            let outcome = self.create_folder(account, parent, name)?;
            if timeout == TimeoutOnce::Applied {
                return Err(DomainError::MutationUnknown);
            }
            Ok(outcome)
        })
    }

    fn rename_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
        new_name: &'a str,
    ) -> DriveFuture<'a, RenameOutcome> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            let timeout = self.write_prologue().await?;
            let outcome = self.rename_entry(account, id, new_name)?;
            if timeout == TimeoutOnce::Applied {
                return Err(DomainError::MutationUnknown);
            }
            Ok(outcome)
        })
    }

    fn set_starred<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        starred: bool,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            let timeout = self.write_prologue().await?;
            let results = self.set_starred(account, ids, starred)?;
            if timeout == TimeoutOnce::Applied {
                return Err(DomainError::MutationUnknown);
            }
            Ok(results)
        })
    }

    fn move_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            let timeout = self.write_prologue().await?;
            let results = self.move_entries(account, ids, target)?;
            if timeout == TimeoutOnce::Applied {
                return Err(DomainError::MutationUnknown);
            }
            Ok(results)
        })
    }

    fn copy_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            let timeout = self.write_prologue().await?;
            let results = self.copy_entries(account, ids, target)?;
            if timeout == TimeoutOnce::Applied {
                return Err(DomainError::MutationUnknown);
            }
            Ok(results)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

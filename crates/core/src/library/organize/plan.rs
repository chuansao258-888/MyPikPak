use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use mypikpak_domain::{
    drive::is_internal_staging_name,
    error::DomainError,
    library::{
        FamilyNumber, OrganizeDecision, OrganizeEntry, OrganizeEntryKind, OrganizeMetadataNote,
        OrganizeNameMismatch, OrganizeNoticeReason, OrganizePlan, OrganizePlanNotice,
        OrganizePlanPage, OrganizeReason, OrganizeRow,
    },
};

use super::classify::{
    NameFit, NameShape, better_match, classify_file_name, classify_folder_name, compare_pair_names,
    decide_group, own_folder_name,
};
use super::{OrganizePlanStart, PreviewTurn};
use crate::library::LibraryService;

struct ContainerTask {
    id: String,
    name: String,
    depth: usize,
    tainted: bool,
}

#[derive(Default)]
struct Bucket {
    units: Vec<OrganizeEntry>,
    loose: Vec<OrganizeEntry>,
    tainted: bool,
}

impl LibraryService {
    // reuse-ignore: preview entry point; decide_group is the pure per-group decision helper
    pub fn organize_plan(
        &self,
        expected: &str,
        folder_ids: &[String],
        destination_id: &str,
        all_together: bool,
    ) -> Result<OrganizePlanStart, DomainError> {
        self.organize_plan_of(expected, folder_ids, destination_id, all_together, None)
    }

    // reuse-ignore: the body of organize_plan; a preview also names its turn
    pub(super) fn organize_plan_of(
        &self,
        expected: &str,
        folder_ids: &[String],
        destination_id: &str,
        all_together: bool,
        preview: Option<PreviewTurn>,
    ) -> Result<OrganizePlanStart, DomainError> {
        if folder_ids.is_empty()
            || folder_ids.len() > crate::limits::LIBRARY_ORGANIZE_MAX_PICKED
            || folder_ids.iter().any(|id| id.trim().is_empty())
            || destination_id.trim().is_empty()
        {
            return Err(DomainError::InvalidInput);
        }
        let picked_set: HashSet<&str> = folder_ids.iter().map(String::as_str).collect();
        if picked_set.len() != folder_ids.len() {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let Some(generation) = self.store.organize_read_generation(&account)? else {
            return Err(DomainError::DriveNotFound);
        };
        let roots: HashSet<String> = self
            .store
            .roots(&account)?
            .into_iter()
            .map(|root| root.root_id)
            .collect();

        let destination_path =
            self.store
                .organize_read_path(&account, generation, destination_id)?;
        let Some(dest_node) = destination_path.first() else {
            return Err(DomainError::InvalidInput);
        };
        if !dest_node.folder {
            return Err(DomainError::InvalidInput);
        }
        if !destination_path
            .iter()
            .any(|node| roots.contains(&node.entry_id))
        {
            return Err(DomainError::InvalidInput);
        }
        for node in &destination_path {
            if roots.contains(&node.entry_id) {
                continue;
            }
            if matches!(classify_folder_name(&node.name, false), NameShape::Unit(_)) {
                return Err(DomainError::InvalidInput);
            }
        }

        let mut notices: Vec<OrganizePlanNotice> = Vec::new();
        let destination_children =
            self.store
                .organize_children(&account, generation, destination_id)?;
        let destination_complete = destination_children.complete;
        if !destination_complete {
            notices.push(OrganizePlanNotice {
                folder_id: destination_id.to_owned(),
                name: dest_node.name.clone(),
                reason: OrganizeNoticeReason::IncompleteIndex,
            });
        }
        let taken_names: HashSet<String> = destination_children
            .entries
            .iter()
            .map(|entry| crate::search::fold_name(&entry.name))
            .collect();

        let mut buckets: BTreeMap<FamilyNumber, Bucket> = BTreeMap::new();
        let mut container_names: HashMap<String, String> = HashMap::new();
        let mut loose_parents: HashSet<String> = HashSet::new();
        let mut queue: VecDeque<ContainerTask> = VecDeque::new();

        for picked in folder_ids {
            let path = self
                .store
                .organize_read_path(&account, generation, picked)?;
            let Some(node) = path.first() else {
                notices.push(OrganizePlanNotice {
                    folder_id: picked.clone(),
                    name: String::new(),
                    reason: OrganizeNoticeReason::NotIndexed,
                });
                continue;
            };
            if !node.folder {
                notices.push(OrganizePlanNotice {
                    folder_id: picked.clone(),
                    name: node.name.clone(),
                    reason: OrganizeNoticeReason::NotIndexed,
                });
                continue;
            }
            if path
                .iter()
                .skip(1)
                .any(|ancestor| picked_set.contains(ancestor.entry_id.as_str()))
            {
                continue;
            }
            let is_root = roots.contains(picked);
            container_names.insert(picked.clone(), node.name.clone());
            match classify_folder_name(&node.name, is_root) {
                NameShape::Unit(key) => {
                    buckets.entry(key).or_default().units.push(OrganizeEntry {
                        entry_id: node.entry_id.clone(),
                        parent_id: node.parent_id.clone().unwrap_or_default(),
                        name: node.name.clone(),
                        kind: OrganizeEntryKind::Unit,
                        size_bytes: node.size_bytes,
                    });
                }
                NameShape::Container | NameShape::Loose { .. } | NameShape::Ignored => {
                    queue.push_back(ContainerTask {
                        id: node.entry_id.clone(),
                        name: node.name.clone(),
                        depth: 1,
                        tainted: false,
                    });
                }
            }
        }

        let mut visited: HashSet<String> = HashSet::new();
        while let Some(task) = queue.pop_front() {
            if !visited.insert(task.id.clone()) {
                continue;
            }
            let children = self
                .store
                .organize_children(&account, generation, &task.id)?;
            let tainted = task.tainted || !children.complete;
            if !children.complete {
                notices.push(OrganizePlanNotice {
                    folder_id: task.id.clone(),
                    name: task.name.clone(),
                    reason: OrganizeNoticeReason::IncompleteIndex,
                });
            }
            container_names.insert(task.id.clone(), task.name.clone());
            for entry in children.entries {
                if is_internal_staging_name(&entry.name) {
                    continue;
                }
                if entry.folder {
                    match classify_folder_name(&entry.name, roots.contains(&entry.entry_id)) {
                        NameShape::Unit(key) => {
                            let bucket = buckets.entry(key).or_default();
                            bucket.tainted |= tainted;
                            bucket.units.push(OrganizeEntry {
                                entry_id: entry.entry_id,
                                parent_id: task.id.clone(),
                                name: entry.name,
                                kind: OrganizeEntryKind::Unit,
                                size_bytes: entry.size_bytes,
                            });
                        }
                        NameShape::Container | NameShape::Loose { .. } | NameShape::Ignored => {
                            if task.depth >= crate::limits::LIBRARY_ORGANIZE_MAX_DEPTH {
                                notices.push(OrganizePlanNotice {
                                    folder_id: entry.entry_id,
                                    name: entry.name,
                                    reason: OrganizeNoticeReason::DepthEnded,
                                });
                            } else {
                                queue.push_back(ContainerTask {
                                    id: entry.entry_id,
                                    name: entry.name,
                                    depth: task.depth + 1,
                                    tainted,
                                });
                            }
                        }
                    }
                } else if let NameShape::Loose { key, kind } =
                    classify_file_name(&entry.name, &entry.category)
                {
                    let bucket = buckets.entry(key).or_default();
                    bucket.tainted |= tainted;
                    loose_parents.insert(task.id.clone());
                    bucket.loose.push(OrganizeEntry {
                        entry_id: entry.entry_id,
                        parent_id: task.id.clone(),
                        name: entry.name,
                        kind,
                        size_bytes: entry.size_bytes,
                    });
                }
            }
        }

        let mut metadata_kept = Vec::new();
        if !loose_parents.is_empty() {
            let ids: Vec<String> = loose_parents.into_iter().collect();
            let mut with_metadata = self.store.organize_read_metadata_folders(&account, &ids)?;
            with_metadata.sort();
            with_metadata.dedup();
            for folder_id in with_metadata {
                let name = container_names.get(&folder_id).cloned().unwrap_or_default();
                metadata_kept.push(OrganizeMetadataNote { folder_id, name });
            }
        }

        let all_candidates: Vec<(FamilyNumber, String, bool)> = buckets
            .iter()
            .flat_map(|(key, bucket)| {
                let unit_key = key.clone();
                let video_key = key.clone();
                bucket
                    .units
                    .iter()
                    .map(move |entry| (unit_key.clone(), entry.name.clone(), false))
                    .chain(
                        bucket
                            .loose
                            .iter()
                            .filter(|entry| entry.kind == OrganizeEntryKind::Video)
                            .map(move |entry| (video_key.clone(), entry.name.clone(), true)),
                    )
            })
            .collect();

        let mut rows: Vec<OrganizeRow> = Vec::with_capacity(buckets.len());
        let rows_tainted = !destination_complete;
        for (key, mut bucket) in buckets {
            bucket.units.sort_by(|a, b| {
                a.name
                    .cmp(&b.name)
                    .then_with(|| a.entry_id.cmp(&b.entry_id))
            });
            bucket.loose.sort_by(|a, b| {
                a.kind
                    .cmp(&b.kind)
                    .then_with(|| a.name.cmp(&b.name))
                    .then_with(|| a.entry_id.cmp(&b.entry_id))
            });
            let decision_result = decide_group(&bucket.units, &bucket.loose, all_together);
            let mut decision = decision_result.decision;
            let mut reason = decision_result.reason;
            let shape = decision_result.shape;
            let mut ticked = !matches!(decision, OrganizeDecision::LeftOut);

            let largest_video = bucket
                .loose
                .iter()
                .filter(|entry| entry.kind == OrganizeEntryKind::Video)
                .min_by(|a, b| {
                    let size_a = a.size_bytes.unwrap_or(0);
                    let size_b = b.size_bytes.unwrap_or(0);
                    size_b
                        .cmp(&size_a)
                        .then_with(|| a.entry_id.cmp(&b.entry_id))
                });
            let unit = bucket.units.first();
            let mut target_folder_name = match shape {
                Some(OrganizeDecision::Pair) => unit.map(|entry| entry.name.clone()),
                Some(OrganizeDecision::OwnFolder) => {
                    largest_video.map(|entry| own_folder_name(&entry.name))
                }
                Some(OrganizeDecision::MoveOnly) => unit.map(|entry| entry.name.clone()),
                _ => None,
            };
            if target_folder_name.as_deref().is_some_and(str::is_empty) {
                target_folder_name = None;
            }
            let mut mismatch = None;
            if bucket.tainted || rows_tainted {
                decision = OrganizeDecision::LeftOut;
                reason = Some(OrganizeReason::IncompleteIndex);
                ticked = false;
            } else if let Some(target) = &target_folder_name
                && taken_names.contains(&crate::search::fold_name(target))
            {
                decision = OrganizeDecision::LeftOut;
                reason = Some(OrganizeReason::NameTaken);
                ticked = false;
            } else if decision == OrganizeDecision::Pair
                && let (Some(unit), Some(video)) = (unit, largest_video)
            {
                match compare_pair_names(&unit.name, &video.name) {
                    NameFit::Fit => {}
                    NameFit::OneSideHasNoTitle => {}
                    NameFit::Mismatch => {
                        let others: Vec<(FamilyNumber, String, bool)> = all_candidates
                            .iter()
                            .filter(|(other, _, _)| other != &key)
                            .cloned()
                            .collect();
                        let better = better_match(&unit.name, &video.name, &others);
                        decision = OrganizeDecision::LeftOut;
                        reason = Some(OrganizeReason::SameNumberDifferentName);
                        ticked = false;
                        mismatch = Some(OrganizeNameMismatch {
                            unit_name: unit.name.clone(),
                            loose_name: video.name.clone(),
                            better,
                        });
                    }
                }
            }

            let unit_id = unit.map(|entry| entry.entry_id.clone());
            let mut entries = Vec::with_capacity(bucket.units.len() + bucket.loose.len());
            entries.extend(bucket.units.iter().cloned());
            entries.extend(bucket.loose.iter().cloned());
            rows.push(OrganizeRow {
                key,
                decision,
                reason,
                ticked,
                shape,
                unit_id,
                target_folder_name,
                entries,
                mismatch,
            });
        }

        let plan_id = crate::shared::ids::new_id(
            format!("organize:{expected}:{epoch}:{}", self.store.now_ms()).as_bytes(),
        );
        let total = u32::try_from(rows.len()).map_err(|_| DomainError::StorageFailed)?;
        let ready = u32::try_from(rows.iter().filter(|row| row.ticked).count())
            .map_err(|_| DomainError::StorageFailed)?;
        let left_out = u32::try_from(rows.iter().filter(|row| row.reason.is_some()).count())
            .map_err(|_| DomainError::StorageFailed)?;
        let page = page_of(&rows, None, crate::limits::LIBRARY_ORGANIZE_PAGE_SIZE)?;
        let plan = OrganizePlan {
            plan_id: plan_id.clone(),
            destination_id: destination_id.to_owned(),
            all_together,
            rows,
            notices: notices.clone(),
            metadata_kept: metadata_kept.clone(),
            total,
            ready,
            left_out,
        };
        self.refence(expected, epoch, &account)?;
        self.organize_state
            .store_plan(plan, expected, epoch, preview, self.store.now_ms())?;
        self.organize_state
            .watch_session(expected, epoch, &self.session, &self.tasks);
        Ok(OrganizePlanStart {
            plan_id,
            destination_id: destination_id.to_owned(),
            all_together,
            total,
            ready,
            left_out,
            page,
            notices,
            metadata_kept,
        })
    }

    pub fn organize_plan_page(
        &self,
        expected: &str,
        plan_id: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<OrganizePlanPage, DomainError> {
        if limit == 0 || limit > crate::limits::LIBRARY_ORGANIZE_PAGE_MAX {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let plan = self
            .organize_state
            .plan(expected, epoch, plan_id, self.store.now_ms())?;
        let page = page_of(&plan.rows, cursor, limit)?;
        self.refence(expected, epoch, &account)?;
        Ok(page)
    }

    /// Ruling 1: counts active organize runs plus open plans used within `idle_ms`.
    // reuse-ignore: public LibraryService wrapper delegating to organize_state.active_work_count
    pub fn organize_busy_count(&self, idle_ms: i64) -> usize {
        self.organize_state
            .active_work_count(self.store.now_ms(), idle_ms)
    }
}

fn page_of(
    rows: &[OrganizeRow],
    cursor: Option<&str>,
    limit: u32,
) -> Result<OrganizePlanPage, DomainError> {
    let offset = match cursor {
        None => 0usize,
        Some(cursor) => cursor
            .parse::<usize>()
            .map_err(|_| DomainError::InvalidCursor)?,
    };
    if offset > rows.len() {
        return Err(DomainError::InvalidCursor);
    }
    let limit = usize::try_from(limit).map_err(|_| DomainError::InvalidInput)?;
    let end = offset.saturating_add(limit).min(rows.len());
    let next_cursor = (end < rows.len()).then(|| end.to_string());
    Ok(OrganizePlanPage {
        rows: rows[offset..end].to_vec(),
        next_cursor,
    })
}

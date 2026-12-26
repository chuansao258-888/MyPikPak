use std::collections::{HashMap, HashSet};

use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeEntryOutcome, OrganizeIndexEntry, OrganizeIssue, OrganizeIssueOutcome,
        OrganizeJournalEntry, OrganizeRun, OrganizeRunCounts, OrganizeRunStatus,
    },
};

pub(super) struct StatusSummary {
    pub(super) counts: OrganizeRunCounts,
    pub(super) current_name: Option<String>,
    pub(super) can_undo: bool,
    pub(super) issues: Vec<OrganizeIssue>,
    pub(super) issues_total: u32,
}

struct GroupAcc<'a> {
    group_key: &'a str,
    folder_name: Option<&'a str>,
    first_id: &'a str,
    first_name: &'a str,
    intended_parent: Option<&'a str>,
    entry_indices: Vec<usize>,
    has_planned_or_pending: bool,
    has_pending: bool,
    failed_reason: Option<String>,
    skipped_reason: Option<String>,
    undo_actionable: bool,
    undo_all_undone: bool,
    undo_has_left: bool,
    undo_has_remaining: bool,
}

// reuse-ignore: single-pass group accumulator for run counts and status issues; run_undo_group drives undo I/O
fn collect_groups(entries: &[OrganizeJournalEntry]) -> (Vec<GroupAcc<'_>>, bool) {
    let mut groups: Vec<GroupAcc<'_>> = Vec::new();
    let mut slots: HashMap<&str, usize> = HashMap::new();
    let mut has_undoable = false;
    for (idx, entry) in entries.iter().enumerate() {
        if matches!(
            entry.outcome,
            OrganizeEntryOutcome::Moved
                | OrganizeEntryOutcome::Pending
                | OrganizeEntryOutcome::Unknown
        ) {
            has_undoable = true;
        }
        let slot = match slots.get(entry.group_key.as_str()) {
            Some(&slot) => slot,
            None => {
                let slot = groups.len();
                slots.insert(entry.group_key.as_str(), slot);
                groups.push(GroupAcc {
                    group_key: &entry.group_key,
                    folder_name: None,
                    first_id: &entry.entry_id,
                    first_name: &entry.name,
                    intended_parent: None,
                    entry_indices: Vec::new(),
                    has_planned_or_pending: false,
                    has_pending: false,
                    failed_reason: None,
                    skipped_reason: None,
                    undo_actionable: false,
                    undo_all_undone: true,
                    undo_has_left: false,
                    undo_has_remaining: false,
                });
                slot
            }
        };
        let group = &mut groups[slot];
        group.entry_indices.push(idx);
        if entry.is_folder_create {
            group.folder_name = Some(&entry.name);
        } else if group.folder_name.is_none() {
            if group.intended_parent == Some(entry.entry_id.as_str()) {
                group.folder_name = Some(&entry.name);
            } else if !entry.intended_parent.is_empty() && entry.intended_parent == group.first_id {
                group.folder_name = Some(group.first_name);
            }
            if group.intended_parent.is_none() && !entry.intended_parent.is_empty() {
                group.intended_parent = Some(&entry.intended_parent);
            }
        }
        match entry.outcome {
            OrganizeEntryOutcome::Planned => {
                group.has_planned_or_pending = true;
            }
            OrganizeEntryOutcome::Pending => {
                group.has_planned_or_pending = true;
                group.has_pending = true;
            }
            OrganizeEntryOutcome::Failed => {
                if group.failed_reason.is_none() {
                    group.failed_reason = Some(
                        entry
                            .left_reason
                            .clone()
                            .unwrap_or_else(|| "failed".to_owned()),
                    );
                }
            }
            OrganizeEntryOutcome::Unknown => {
                if group.failed_reason.is_none() {
                    group.failed_reason = Some(
                        entry
                            .left_reason
                            .clone()
                            .unwrap_or_else(|| "outcome_unknown".to_owned()),
                    );
                }
            }
            OrganizeEntryOutcome::SkippedChanged => {
                if group.skipped_reason.is_none() {
                    group.skipped_reason = Some(
                        entry
                            .left_reason
                            .clone()
                            .unwrap_or_else(|| "changed".to_owned()),
                    );
                }
            }
            OrganizeEntryOutcome::SkippedUnfinished => {
                if group.skipped_reason.is_none() {
                    group.skipped_reason = Some(
                        entry
                            .left_reason
                            .clone()
                            .unwrap_or_else(|| "unfinished_write".to_owned()),
                    );
                }
            }
            OrganizeEntryOutcome::Left => {
                if group.skipped_reason.is_none() {
                    group.skipped_reason = Some(
                        entry
                            .left_reason
                            .clone()
                            .unwrap_or_else(|| "left".to_owned()),
                    );
                }
            }
            OrganizeEntryOutcome::Moved | OrganizeEntryOutcome::Undone => {}
        }
        let actionable = matches!(
            entry.outcome,
            OrganizeEntryOutcome::Moved
                | OrganizeEntryOutcome::Pending
                | OrganizeEntryOutcome::Unknown
                | OrganizeEntryOutcome::Undone
        );
        if actionable {
            group.undo_actionable = true;
            if entry.outcome != OrganizeEntryOutcome::Undone {
                group.undo_all_undone = false;
                if entry.undo_left_reason.is_none() {
                    group.undo_has_remaining = true;
                }
            }
        }
        if entry.undo_left_reason.is_some() {
            group.undo_actionable = true;
            group.undo_has_left = true;
            group.undo_all_undone = false;
        }
    }
    (groups, has_undoable)
}

fn counts_from_groups(groups: &[GroupAcc<'_>], undo: bool) -> OrganizeRunCounts {
    let mut counts = OrganizeRunCounts::default();
    if undo {
        for group in groups {
            if !group.undo_actionable {
                continue;
            }
            counts.total = counts.total.saturating_add(1);
            if group.undo_has_left {
                counts.failed = counts.failed.saturating_add(1);
            } else if group.undo_all_undone {
                counts.done = counts.done.saturating_add(1);
            }
        }
    } else {
        counts.total = u32::try_from(groups.len()).unwrap_or(u32::MAX);
        for group in groups {
            if !group.has_planned_or_pending {
                counts.done = counts.done.saturating_add(1);
            }
            if group.failed_reason.is_some() {
                counts.failed = counts.failed.saturating_add(1);
            } else if !group.has_planned_or_pending {
                if group.skipped_reason.is_some() {
                    counts.skipped = counts.skipped.saturating_add(1);
                } else {
                    counts.moved = counts.moved.saturating_add(1);
                }
            }
        }
    }
    counts
}

pub(super) fn summarize_counts(entries: &[OrganizeJournalEntry], undo: bool) -> OrganizeRunCounts {
    let (groups, _) = collect_groups(entries);
    counts_from_groups(&groups, undo)
}

fn issue_of(group: &GroupAcc<'_>) -> Option<(OrganizeIssueOutcome, String)> {
    if let Some(reason) = &group.failed_reason {
        Some((OrganizeIssueOutcome::Failed, reason.clone()))
    } else if !group.has_planned_or_pending
        && let Some(reason) = &group.skipped_reason
    {
        Some((OrganizeIssueOutcome::Skipped, reason.clone()))
    } else {
        None
    }
}

fn current_group_slot(groups: &[GroupAcc<'_>], undo: bool, is_active: bool) -> Option<usize> {
    if !is_active {
        return None;
    }
    if undo {
        (0..groups.len())
            .rev()
            .find(|&slot| groups[slot].has_pending)
            .or_else(|| {
                (0..groups.len())
                    .rev()
                    .find(|&slot| groups[slot].undo_has_remaining)
            })
    } else {
        (0..groups.len())
            .find(|&slot| groups[slot].has_pending)
            .or_else(|| (0..groups.len()).find(|&slot| groups[slot].has_planned_or_pending))
    }
}

// reuse-ignore: batched local index lookup for status issue names; group_heads fetches live remote heads
fn resolve_names(
    destination_id: &str,
    entries: &[OrganizeJournalEntry],
    groups: &[GroupAcc<'_>],
    slots: &[usize],
    lookup: &dyn Fn(&[String]) -> Result<Vec<OrganizeIndexEntry>, DomainError>,
) -> Result<HashMap<usize, String>, DomainError> {
    let mut names: HashMap<usize, String> = HashMap::with_capacity(slots.len());
    let mut need_parent: Vec<usize> = Vec::new();
    for &slot in slots {
        if names.contains_key(&slot) {
            continue;
        }
        let group = &groups[slot];
        if let Some(folder_name) = group.folder_name {
            names.insert(slot, folder_name.to_owned());
        } else if group
            .intended_parent
            .is_some_and(|parent| !parent.is_empty() && parent != destination_id)
        {
            need_parent.push(slot);
        } else if group.entry_indices.len() <= 1 {
            names.insert(slot, group.first_name.to_owned());
        } else {
            need_parent.push(slot);
        }
    }
    if need_parent.is_empty() {
        return Ok(names);
    }

    let parent_ids: Vec<String> = need_parent
        .iter()
        .filter_map(|&slot| groups[slot].intended_parent)
        .filter(|parent| !parent.is_empty() && *parent != destination_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let folder_by_id: HashMap<String, String> = if parent_ids.is_empty() {
        HashMap::new()
    } else {
        lookup(&parent_ids)?
            .into_iter()
            .filter(|entry| entry.folder)
            .map(|entry| (entry.entry_id, entry.name))
            .collect()
    };

    let mut need_size: Vec<usize> = Vec::new();
    for slot in need_parent {
        if let Some(parent) = groups[slot].intended_parent
            && let Some(folder_name) = folder_by_id.get(parent)
        {
            names.insert(slot, folder_name.clone());
        } else if groups[slot].entry_indices.len() <= 1 {
            names.insert(slot, groups[slot].first_name.to_owned());
        } else {
            need_size.push(slot);
        }
    }
    if need_size.is_empty() {
        return Ok(names);
    }

    let entry_ids: Vec<String> = need_size
        .iter()
        .flat_map(|&slot| groups[slot].entry_indices.iter().copied())
        .map(|idx| entries[idx].entry_id.as_str())
        .collect::<HashSet<_>>()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let size_by_id: HashMap<String, u64> = if entry_ids.is_empty() {
        HashMap::new()
    } else {
        lookup(&entry_ids)?
            .into_iter()
            .filter_map(|entry| entry.size_bytes.map(|size| (entry.entry_id, size)))
            .collect()
    };
    for slot in need_size {
        let group = &groups[slot];
        let mut best_name = group.first_name;
        let mut best_size: Option<u64> = None;
        for &idx in &group.entry_indices {
            let entry = &entries[idx];
            if let Some(&size) = size_by_id.get(&entry.entry_id)
                && best_size.is_none_or(|current| size > current)
            {
                best_size = Some(size);
                best_name = &entry.name;
            }
        }
        names.insert(slot, best_name.to_owned());
    }
    Ok(names)
}

// reuse-ignore: single-pass status projection for OrganizeStatusView (LIB-B52/B53)
pub(super) fn summarize_status(
    run: &OrganizeRun,
    entries: &[OrganizeJournalEntry],
    is_active: bool,
    lookup: &dyn Fn(&[String]) -> Result<Vec<OrganizeIndexEntry>, DomainError>,
) -> Result<StatusSummary, DomainError> {
    let (groups, has_undoable) = collect_groups(entries);
    let undo = matches!(
        run.status,
        OrganizeRunStatus::Undoing | OrganizeRunStatus::Undone
    );
    let counts = counts_from_groups(&groups, undo);
    let can_undo = !is_active
        && match run.status {
            OrganizeRunStatus::Undoing => true,
            OrganizeRunStatus::Done | OrganizeRunStatus::Stopped | OrganizeRunStatus::Failed => {
                has_undoable
            }
            OrganizeRunStatus::Planned | OrganizeRunStatus::Running | OrganizeRunStatus::Undone => {
                false
            }
        };
    let mut issue_slots: Vec<(usize, OrganizeIssueOutcome, String)> = Vec::new();
    let mut issues_total: u32 = 0;
    for (slot, group) in groups.iter().enumerate() {
        if let Some((outcome, reason)) = issue_of(group) {
            issues_total = issues_total.saturating_add(1);
            if issue_slots.len() < crate::limits::LIBRARY_ORGANIZE_STATUS_ITEMS_MAX {
                issue_slots.push((slot, outcome, reason));
            }
        }
    }
    let current_slot = current_group_slot(&groups, undo, is_active);
    let mut name_slots: Vec<usize> = issue_slots.iter().map(|(slot, _, _)| *slot).collect();
    if let Some(slot) = current_slot {
        name_slots.push(slot);
    }
    let names = resolve_names(&run.destination_id, entries, &groups, &name_slots, lookup)?;
    let issues = issue_slots
        .into_iter()
        .map(|(slot, outcome, reason)| OrganizeIssue {
            group_key: groups[slot].group_key.to_owned(),
            name: names
                .get(&slot)
                .cloned()
                .unwrap_or_else(|| groups[slot].first_name.to_owned()),
            outcome,
            reason,
        })
        .collect();
    let current_name = current_slot.map(|slot| {
        names
            .get(&slot)
            .cloned()
            .unwrap_or_else(|| groups[slot].first_name.to_owned())
    });
    Ok(StatusSummary {
        counts,
        current_name,
        can_undo,
        issues,
        issues_total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::library::{
        OrganizeStatusView, OrganizeUndoLeft, OrganizeUndoLeftReason, OrganizeUndoResult,
    };

    fn empty_lookup(_ids: &[String]) -> Result<Vec<OrganizeIndexEntry>, DomainError> {
        Ok(Vec::new())
    }

    fn run(status: OrganizeRunStatus) -> OrganizeRun {
        OrganizeRun {
            run_id: "r1".to_owned(),
            plan_id: "p1".to_owned(),
            status,
            destination_id: "dest".to_owned(),
            all_together: true,
            created_at: 1,
            started_at: 1,
            updated_at: 1,
            finished_at: None,
            error_code: None,
            resume_at: None,
        }
    }

    fn entry(
        seq: u32,
        group: &str,
        id: &str,
        name: &str,
        intended_parent: &str,
        outcome: OrganizeEntryOutcome,
    ) -> OrganizeJournalEntry {
        OrganizeJournalEntry {
            run_id: "r1".to_owned(),
            seq,
            group_key: group.to_owned(),
            entry_id: id.to_owned(),
            name: name.to_owned(),
            parent_before: "box".to_owned(),
            intended_parent: intended_parent.to_owned(),
            request_id: None,
            outcome,
            made_folder: None,
            is_folder_create: false,
            updated_at: 1,
            left_reason: None,
            undo_request: false,
            undo_left_reason: None,
        }
    }

    #[test]
    fn lib_b52_one_video_and_800_pictures_count_as_one_group_forward_and_back() {
        let mut entries = Vec::with_capacity(802);
        let mut folder = entry(
            0,
            "th|n0501",
            "make:0",
            "n0501.title",
            "dest",
            OrganizeEntryOutcome::Moved,
        );
        folder.is_folder_create = true;
        folder.made_folder = Some("f0".to_owned());
        entries.push(folder);
        entries.push(entry(
            1,
            "th|n0501",
            "v",
            "n0501.wmv",
            "f0",
            OrganizeEntryOutcome::Moved,
        ));
        for i in 0..800_u32 {
            entries.push(entry(
                i + 2,
                "th|n0501",
                &format!("p{i}"),
                "n0501.jpg",
                "f0",
                OrganizeEntryOutcome::Moved,
            ));
        }
        assert_eq!(
            summarize_counts(&entries, false),
            OrganizeRunCounts {
                total: 1,
                done: 1,
                moved: 1,
                skipped: 0,
                failed: 0,
            }
        );
        for row in &mut entries {
            row.outcome = OrganizeEntryOutcome::Undone;
        }
        assert_eq!(
            summarize_counts(&entries, true),
            OrganizeRunCounts {
                total: 1,
                done: 1,
                moved: 0,
                skipped: 0,
                failed: 0,
            }
        );
    }

    #[test]
    fn lib_b52_group_with_one_failed_file_is_failed() {
        let entries = vec![
            entry(
                0,
                "th|n0101",
                "v1",
                "n0101.wmv",
                "u1",
                OrganizeEntryOutcome::Moved,
            ),
            entry(
                1,
                "th|n0101",
                "p1",
                "n0101.jpg",
                "u1",
                OrganizeEntryOutcome::Failed,
            ),
            entry(
                2,
                "th|n0101",
                "u1",
                "n0101.set",
                "dest",
                OrganizeEntryOutcome::Moved,
            ),
        ];
        let summary = summarize_status(
            &run(OrganizeRunStatus::Stopped),
            &entries,
            false,
            &empty_lookup,
        )
        .unwrap();
        assert_eq!(
            summary.counts,
            OrganizeRunCounts {
                total: 1,
                done: 1,
                moved: 0,
                skipped: 0,
                failed: 1,
            }
        );
        assert_eq!(summary.issues_total, 1);
        assert_eq!(
            summary.issues,
            vec![OrganizeIssue {
                group_key: "th|n0101".to_owned(),
                name: "n0101.set".to_owned(),
                outcome: OrganizeIssueOutcome::Failed,
                reason: "failed".to_owned(),
            }]
        );
    }

    #[test]
    fn lib_b53_issue_name_uses_folder_else_largest_entry() {
        let mut small = entry(
            0,
            "g|1",
            "p1",
            "small.jpg",
            "dest",
            OrganizeEntryOutcome::Failed,
        );
        small.left_reason = Some("failed".to_owned());
        let big = entry(
            1,
            "g|1",
            "v1",
            "big.wmv",
            "dest",
            OrganizeEntryOutcome::Moved,
        );
        let index = vec![
            OrganizeIndexEntry {
                entry_id: "p1".to_owned(),
                parent_id: Some("box".to_owned()),
                name: "small.jpg".to_owned(),
                folder: false,
                category: "image".to_owned(),
                size_bytes: Some(100),
            },
            OrganizeIndexEntry {
                entry_id: "v1".to_owned(),
                parent_id: Some("box".to_owned()),
                name: "big.wmv".to_owned(),
                folder: false,
                category: "video".to_owned(),
                size_bytes: Some(9_000),
            },
        ];
        let summary = summarize_status(
            &run(OrganizeRunStatus::Stopped),
            &[small, big],
            false,
            &|ids| {
                Ok(index
                    .iter()
                    .filter(|entry| ids.contains(&entry.entry_id))
                    .cloned()
                    .collect())
            },
        )
        .unwrap();
        assert_eq!(summary.issues.len(), 1);
        assert_eq!(summary.issues[0].name, "big.wmv");
    }

    #[test]
    fn lib_b53_760_groups_with_300_issues_caps_at_200_and_serializes_under_100kb() {
        let mut entries = Vec::with_capacity(760);
        for i in 0..760_u32 {
            let group = format!("th|n{i:04}");
            let (outcome, left_reason) = if i < 150 {
                (OrganizeEntryOutcome::Failed, None)
            } else if i < 300 {
                (OrganizeEntryOutcome::Left, Some("name_taken".to_owned()))
            } else {
                (OrganizeEntryOutcome::Moved, None)
            };
            let mut row = entry(
                i,
                &group,
                &format!("u{i}"),
                &format!("n{i:04}.星降る夜の手紙.朝霧みなと"),
                "dest",
                outcome,
            );
            row.left_reason = left_reason;
            entries.push(row);
        }
        let run = run(OrganizeRunStatus::Done);
        let summary = summarize_status(&run, &entries, false, &empty_lookup).unwrap();
        assert_eq!(
            summary.counts,
            OrganizeRunCounts {
                total: 760,
                done: 760,
                moved: 460,
                skipped: 150,
                failed: 150,
            }
        );
        assert_eq!(
            summary.issues.len(),
            crate::limits::LIBRARY_ORGANIZE_STATUS_ITEMS_MAX
        );
        assert_eq!(summary.issues_total, 300);
        let left: Vec<OrganizeUndoLeft> = (0..crate::limits::LIBRARY_ORGANIZE_STATUS_ITEMS_MAX)
            .map(|i| OrganizeUndoLeft {
                entry_id: format!("e{i}"),
                name: format!("n{i:04}.星降る夜の手紙.wmv"),
                reason: OrganizeUndoLeftReason::Gone,
            })
            .collect();
        let view = OrganizeStatusView {
            seq: 0,
            run,
            counts: summary.counts,
            current_name: summary.current_name,
            can_undo: summary.can_undo,
            issues: summary.issues,
            issues_total: summary.issues_total,
            undo: OrganizeUndoResult {
                restored: 460,
                trashed_folders: 0,
                left,
                left_total: 250,
            },
        };
        let bytes = serde_json::to_vec(&view).unwrap();
        assert!(
            bytes.len() < 100_000,
            "serialized status was {} bytes",
            bytes.len()
        );
    }
}

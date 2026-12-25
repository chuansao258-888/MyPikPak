use std::collections::HashSet;
use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeDecision, OrganizeEntryKind, OrganizeEntryOutcome, OrganizeJournalEntry,
        OrganizePlan, OrganizeRun, OrganizeRunStatus,
    },
};

use crate::library::LibraryStore;

pub(in crate::library::organize) fn new_request_id(run_id: &str, seq: u32, now: i64) -> String {
    let tag = crate::shared::ids::new_id(format!("organize:{run_id}:{seq}:{now}").as_bytes());
    format!("org:{run_id}:{seq}:{tag}")
}

pub(super) async fn journal_entry(
    store: &Arc<dyn LibraryStore>,
    account: &str,
    entry: &OrganizeJournalEntry,
) -> Result<(), DomainError> {
    let store = Arc::clone(store);
    let account = account.to_owned();
    let entry = entry.clone();
    crate::shared::store_call::store_call(move || store.organize_save_entry(&account, &entry)).await
}

// reuse-ignore: batched journal save; journal_entry persists one journal row
pub(super) async fn journal_entries(
    store: &Arc<dyn LibraryStore>,
    account: &str,
    entries: &[OrganizeJournalEntry],
) -> Result<(), DomainError> {
    let store = Arc::clone(store);
    let account = account.to_owned();
    let entries = entries.to_vec();
    crate::shared::store_call::store_call(move || store.organize_save_entries(&account, &entries))
        .await
}

pub(super) async fn journal_run(
    store: &Arc<dyn LibraryStore>,
    account: &str,
    run_id: &str,
    status: OrganizeRunStatus,
    error_code: Option<&str>,
    finished_at: Option<i64>,
    updated_at: i64,
) -> Result<(), DomainError> {
    let store = Arc::clone(store);
    let account = account.to_owned();
    let run_id = run_id.to_owned();
    let error_code = error_code.map(str::to_owned);
    crate::shared::store_call::store_call(move || {
        store.organize_save_run(
            &account,
            &run_id,
            status,
            error_code.as_deref(),
            finished_at,
            updated_at,
        )
    })
    .await
}

pub(super) async fn journal_wait(
    store: &Arc<dyn LibraryStore>,
    account: &str,
    run_id: &str,
    error_code: Option<&str>,
    resume_at: Option<i64>,
    updated_at: i64,
) -> Result<(), DomainError> {
    let store = Arc::clone(store);
    let account = account.to_owned();
    let run_id = run_id.to_owned();
    let error_code = error_code.map(str::to_owned);
    crate::shared::store_call::store_call(move || {
        store.organize_set_wait(
            &account,
            &run_id,
            error_code.as_deref(),
            resume_at,
            updated_at,
        )
    })
    .await
}

pub(super) async fn load_run(
    store: &Arc<dyn LibraryStore>,
    account: &str,
    run_id: &str,
) -> Result<Option<OrganizeRun>, DomainError> {
    let store = Arc::clone(store);
    let account = account.to_owned();
    let run_id = run_id.to_owned();
    crate::shared::store_call::store_call(move || store.organize_get_run(&account, &run_id)).await
}

pub(super) async fn load_entries(
    store: &Arc<dyn LibraryStore>,
    account: &str,
    run_id: &str,
) -> Result<Vec<OrganizeJournalEntry>, DomainError> {
    let store = Arc::clone(store);
    let account = account.to_owned();
    let run_id = run_id.to_owned();
    crate::shared::store_call::store_call(move || store.organize_list_entries(&account, &run_id))
        .await
}

pub(in crate::library::organize) async fn load_runs(
    store: &Arc<dyn LibraryStore>,
    account: &str,
) -> Result<Vec<OrganizeRun>, DomainError> {
    let store = Arc::clone(store);
    let account = account.to_owned();
    crate::shared::store_call::store_call(move || store.organize_list_runs(&account)).await
}

pub(super) fn terminal(outcome: OrganizeEntryOutcome) -> bool {
    matches!(
        outcome,
        OrganizeEntryOutcome::Moved
            | OrganizeEntryOutcome::Undone
            | OrganizeEntryOutcome::SkippedChanged
            | OrganizeEntryOutcome::SkippedUnfinished
            | OrganizeEntryOutcome::Left
    )
}

// reuse-ignore: journal row builder from a preview plan; organize_plan computes the rows
pub(super) fn plan_entries(
    plan: &OrganizePlan,
    selected_rows: Option<&[String]>,
    run_id: &str,
    now: i64,
) -> Result<Vec<OrganizeJournalEntry>, DomainError> {
    let selected: Option<HashSet<&str>> =
        selected_rows.map(|rows| rows.iter().map(String::as_str).collect());
    let mut entries = Vec::new();
    let mut seq: u32 = 0;
    for row in &plan.rows {
        let chosen =
            match &selected {
                Some(selected) => selected.contains(row.row_id().as_str())
                    && (row.decision != OrganizeDecision::LeftOut
                        || row.reason
                            == Some(
                                mypikpak_domain::library::OrganizeReason::SameNumberDifferentName,
                            ))
                    && row.shape.is_some(),
                None => row.ticked && row.shape.is_some(),
            };
        if !chosen {
            continue;
        }
        let Some(shape) = row.shape else {
            continue;
        };
        let group_key = row.row_id();
        let next = |seq: &mut u32| -> Result<u32, DomainError> {
            let value = *seq;
            *seq = seq.checked_add(1).ok_or(DomainError::StorageFailed)?;
            Ok(value)
        };
        let push_move = |entries: &mut Vec<OrganizeJournalEntry>,
                         seq: &mut u32,
                         entry_id: &str,
                         name: &str,
                         parent_before: &str,
                         intended_parent: &str|
         -> Result<(), DomainError> {
            // ORG-9/A9: an entry whose parent already is the intended one is
            // not a move and never enters the journal as one.
            if parent_before == intended_parent {
                return Ok(());
            }
            entries.push(OrganizeJournalEntry {
                run_id: run_id.to_owned(),
                seq: next(seq)?,
                group_key: group_key.clone(),
                entry_id: entry_id.to_owned(),
                name: name.to_owned(),
                parent_before: parent_before.to_owned(),
                intended_parent: intended_parent.to_owned(),
                request_id: None,
                outcome: OrganizeEntryOutcome::Planned,
                made_folder: None,
                is_folder_create: false,
                updated_at: now,
                left_reason: None,
                undo_request: false,
                undo_left_reason: None,
            });
            Ok(())
        };
        match shape {
            OrganizeDecision::Pair => {
                let Some(unit) = row
                    .entries
                    .iter()
                    .find(|entry| entry.kind == OrganizeEntryKind::Unit)
                else {
                    continue;
                };
                for entry in row
                    .entries
                    .iter()
                    .filter(|entry| entry.kind != OrganizeEntryKind::Unit)
                {
                    push_move(
                        &mut entries,
                        &mut seq,
                        &entry.entry_id,
                        &entry.name,
                        &entry.parent_id,
                        &unit.entry_id,
                    )?;
                }
                push_move(
                    &mut entries,
                    &mut seq,
                    &unit.entry_id,
                    &unit.name,
                    &unit.parent_id,
                    &plan.destination_id,
                )?;
            }
            OrganizeDecision::OwnFolder => {
                let Some(target) = row.target_folder_name.clone() else {
                    continue;
                };
                let create_seq = next(&mut seq)?;
                entries.push(OrganizeJournalEntry {
                    run_id: run_id.to_owned(),
                    seq: create_seq,
                    group_key: group_key.clone(),
                    entry_id: format!("make:{create_seq}"),
                    name: target,
                    parent_before: plan.destination_id.clone(),
                    intended_parent: plan.destination_id.clone(),
                    request_id: None,
                    outcome: OrganizeEntryOutcome::Planned,
                    made_folder: None,
                    is_folder_create: true,
                    updated_at: now,
                    left_reason: None,
                    undo_request: false,
                    undo_left_reason: None,
                });
                for entry in row
                    .entries
                    .iter()
                    .filter(|entry| entry.kind != OrganizeEntryKind::Unit)
                {
                    entries.push(OrganizeJournalEntry {
                        run_id: run_id.to_owned(),
                        seq: next(&mut seq)?,
                        group_key: group_key.clone(),
                        entry_id: entry.entry_id.clone(),
                        name: entry.name.clone(),
                        parent_before: entry.parent_id.clone(),
                        intended_parent: String::new(),
                        request_id: None,
                        outcome: OrganizeEntryOutcome::Planned,
                        made_folder: None,
                        is_folder_create: false,
                        updated_at: now,
                        left_reason: None,
                        undo_request: false,
                        undo_left_reason: None,
                    });
                }
            }
            OrganizeDecision::MoveOnly => {
                let Some(unit) = row
                    .entries
                    .iter()
                    .find(|entry| entry.kind == OrganizeEntryKind::Unit)
                else {
                    continue;
                };
                push_move(
                    &mut entries,
                    &mut seq,
                    &unit.entry_id,
                    &unit.name,
                    &unit.parent_id,
                    &plan.destination_id,
                )?;
            }
            OrganizeDecision::LeftOut => {}
        }
    }
    Ok(entries)
}

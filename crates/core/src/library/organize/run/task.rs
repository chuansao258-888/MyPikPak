use std::collections::HashMap;
use std::sync::Arc;

use mypikpak_domain::library::{
    OrganizeJournalEntry, OrganizeProgressEvent, OrganizeRun, OrganizeRunStatus,
};
use tokio::sync::mpsc::UnboundedSender;

use super::group::GroupEnd;
use super::journal::{load_entries, load_run, terminal};
use super::{Progress, Runner, default_wait_ms, wait_or_stop};
use crate::library::LibraryService;
use crate::library::organize::{ActiveRun, OrganizeCloud};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::library::organize) enum Direction {
    Forward,
    Undo,
}

impl Direction {
    fn is_undo(self) -> bool {
        matches!(self, Self::Undo)
    }

    fn running(self) -> OrganizeRunStatus {
        match self {
            Self::Forward => OrganizeRunStatus::Running,
            Self::Undo => OrganizeRunStatus::Undoing,
        }
    }

    fn finished(self) -> OrganizeRunStatus {
        match self {
            Self::Forward => OrganizeRunStatus::Done,
            Self::Undo => OrganizeRunStatus::Undone,
        }
    }

    fn stopped(self) -> OrganizeRunStatus {
        match self {
            Self::Forward => OrganizeRunStatus::Stopped,
            Self::Undo => OrganizeRunStatus::Undoing,
        }
    }

    fn fails_on_unfinished(self) -> bool {
        match self {
            Self::Forward => true,
            Self::Undo => false,
        }
    }

    fn ordered_groups(self, all: &[OrganizeJournalEntry]) -> Vec<Vec<usize>> {
        let mut groups = group_entries(all);
        if self.is_undo() {
            groups.reverse();
            for indices in &mut groups {
                indices.reverse();
            }
        }
        groups
    }
}

fn group_entries(all: &[OrganizeJournalEntry]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut slots: HashMap<String, usize> = HashMap::new();
    for (index, entry) in all.iter().enumerate() {
        let slot = match slots.get(&entry.group_key) {
            Some(slot) => *slot,
            None => {
                let slot = groups.len();
                slots.insert(entry.group_key.clone(), slot);
                groups.push(Vec::new());
                slot
            }
        };
        groups[slot].push(index);
    }
    groups
}

// reuse-ignore: storage load failure cleanup for a run start/resume; organize_resume is the entry point
async fn fail_load(service: &Arc<LibraryService>, session: &str, run_id: &str) {
    let store = Arc::clone(&service.store);
    if let Ok((_, account)) = service.account_epoch(session) {
        let now = store.now_ms();
        let run = run_id.to_owned();
        let _ = crate::shared::store_call::store_call(move || {
            store.organize_save_run(
                &account,
                &run,
                OrganizeRunStatus::Stopped,
                Some("storage_failed"),
                None,
                now,
            )
        })
        .await;
    }
    service.organize_state.clear_active(session, run_id);
}

// reuse-ignore: group driver loop for forward and undo; run_group executes the entries of one forward group
#[allow(clippy::too_many_arguments)]
pub(in crate::library::organize) async fn run_task(
    service: Arc<LibraryService>,
    session: String,
    epoch: u64,
    account: String,
    run_id: String,
    cloud: Arc<dyn OrganizeCloud>,
    active: Arc<ActiveRun>,
    events: Option<UnboundedSender<OrganizeProgressEvent>>,
    direction: Direction,
    loaded: Option<(OrganizeRun, Vec<OrganizeJournalEntry>)>,
) {
    let store = Arc::clone(&service.store);
    let (run, mut all) = match loaded {
        Some(loaded) => loaded,
        None => {
            let run = match load_run(&store, &account, &run_id).await {
                Ok(Some(run)) => run,
                _ => {
                    fail_load(&service, &session, &run_id).await;
                    return;
                }
            };
            let entries = match load_entries(&store, &account, &run_id).await {
                Ok(entries) => entries,
                Err(_) => {
                    fail_load(&service, &session, &run_id).await;
                    return;
                }
            };
            (run, entries)
        }
    };
    let runner = Runner {
        service: Arc::clone(&service),
        store: Arc::clone(&service.store),
        cloud,
        session: session.clone(),
        epoch,
        account,
        run,
    };
    let mut progress = Progress::new(
        Arc::clone(&service),
        events,
        &session,
        &run_id,
        direction.is_undo(),
    );
    progress.emit(direction.running(), &all, None);
    let groups = direction.ordered_groups(&all);
    let mut failures: u32 = 0;
    let mut refusals: u32 = 0;
    let mut deferred = false;
    let mut stopped: Option<String> = None;
    for indices in groups {
        loop {
            if active.stopped() {
                stopped = Some("stopped".to_owned());
                break;
            }
            if let Err(error) = service.refence(&session, epoch, &runner.account) {
                stopped = Some(crate::transfers::stable_code(error).to_owned());
                break;
            }
            let outcome = {
                let _write = service.writes.lock().await;
                match direction {
                    Direction::Forward => {
                        runner
                            .run_group(&mut all, &indices, &active, &mut progress, &mut failures)
                            .await
                    }
                    Direction::Undo => {
                        runner
                            .run_undo_group(
                                &mut all,
                                &indices,
                                &active,
                                &mut progress,
                                &mut failures,
                            )
                            .await
                    }
                }
            };
            let outcome = match outcome {
                Err(error) if super::is_rate_limited(&error) => {
                    Ok(GroupEnd::RateLimited(super::rate_limit_hint(&error)))
                }
                outcome => outcome,
            };
            match outcome {
                Ok(GroupEnd::Recheck) => continue,
                Ok(GroupEnd::Continue) => {
                    refusals = 0;
                    break;
                }
                Ok(GroupEnd::Defer) => {
                    refusals = 0;
                    deferred = true;
                    break;
                }
                Ok(GroupEnd::Stop(code)) => {
                    stopped = Some(code);
                    break;
                }
                Ok(GroupEnd::RateLimited(hint)) => {
                    if active.stopped() {
                        stopped = Some("stopped".to_owned());
                        break;
                    }
                    refusals = refusals.saturating_add(1);
                    if refusals >= crate::limits::LIBRARY_ORGANIZE_RATE_LIMIT_MAX_REFUSALS {
                        stopped = Some("rate_limit_gave_up".to_owned());
                        break;
                    }
                    let delay_ms = hint.unwrap_or_else(|| default_wait_ms(refusals));
                    let updated_at = runner.now();
                    if runner
                        .set_wait(
                            Some("rate_limited"),
                            Some(updated_at.saturating_add(delay_ms as i64)),
                            updated_at,
                        )
                        .await
                        .is_err()
                    {
                        stopped = Some("storage_failed".to_owned());
                        break;
                    }
                    progress.emit(direction.running(), &all, Some("rate_limited"));
                    if wait_or_stop(&active, delay_ms).await {
                        stopped = Some("stopped".to_owned());
                        break;
                    }
                    if runner.set_wait(None, None, runner.now()).await.is_err() {
                        stopped = Some("storage_failed".to_owned());
                        break;
                    }
                }
                Err(error) => {
                    stopped = Some(crate::transfers::stable_code(error).to_owned());
                    break;
                }
            }
        }
        if stopped.is_some() {
            break;
        }
        tokio::task::yield_now().await;
    }
    let end = match stopped {
        Some(error_code) => Some((direction.stopped(), error_code)),
        None if deferred => Some((
            direction.stopped(),
            crate::transfers::stable_code(
                mypikpak_domain::error::DomainError::DriveInvalidResponse,
            )
            .to_owned(),
        )),
        None if direction.fails_on_unfinished()
            && all.iter().any(|entry| !terminal(entry.outcome)) =>
        {
            Some((direction.stopped(), "failed".to_owned()))
        }
        None => None,
    };
    match end {
        Some((status, error_code)) => {
            let saved = runner.save_run(status, Some(&error_code), None).await;
            service.organize_state.clear_active(&session, &run_id);
            progress.emit(
                status,
                &all,
                Some(if saved.is_ok() {
                    &error_code
                } else {
                    "storage_failed"
                }),
            );
        }
        None => {
            let now = runner.now();
            let status = direction.finished();
            let saved = runner.save_run(status, None, Some(now)).await;
            service.organize_state.clear_active(&session, &run_id);
            if saved.is_ok() {
                progress.emit(status, &all, None);
            } else {
                progress.emit(direction.stopped(), &all, Some("storage_failed"));
            }
        }
    }
    service
        .read_touched_folders(&session, epoch, &runner.account, &all)
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::library::OrganizeEntryOutcome;

    fn entry(seq: u32, group: &str) -> OrganizeJournalEntry {
        OrganizeJournalEntry {
            run_id: "run".to_owned(),
            seq,
            group_key: group.to_owned(),
            entry_id: format!("e{seq}"),
            name: format!("n{seq}"),
            parent_before: "before".to_owned(),
            intended_parent: "after".to_owned(),
            request_id: None,
            outcome: OrganizeEntryOutcome::Planned,
            made_folder: None,
            is_folder_create: false,
            updated_at: 0,
            left_reason: None,
            undo_request: false,
            undo_left_reason: None,
        }
    }

    #[test]
    fn lib_b46_one_driver_takes_forward_order_and_undo_reverse_order() {
        let all = vec![entry(0, "a"), entry(1, "b"), entry(2, "a")];
        assert_eq!(
            Direction::Forward.ordered_groups(&all),
            vec![vec![0, 2], vec![1]]
        );
        assert_eq!(
            Direction::Undo.ordered_groups(&all),
            vec![vec![1], vec![2, 0]]
        );
    }

    #[test]
    fn lib_b45_b46_direction_names_running_done_and_stop_statuses() {
        assert_eq!(Direction::Forward.running(), OrganizeRunStatus::Running);
        assert_eq!(Direction::Undo.running(), OrganizeRunStatus::Undoing);
        assert_eq!(Direction::Forward.finished(), OrganizeRunStatus::Done);
        assert_eq!(Direction::Undo.finished(), OrganizeRunStatus::Undone);
        assert_eq!(Direction::Forward.stopped(), OrganizeRunStatus::Stopped);
        assert_eq!(Direction::Undo.stopped(), OrganizeRunStatus::Undoing);
        assert!(Direction::Forward.fails_on_unfinished());
        assert!(!Direction::Undo.fails_on_unfinished());
    }
}

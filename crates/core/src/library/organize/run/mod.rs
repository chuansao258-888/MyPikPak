mod batch;
mod folder;
mod group;
mod heads;
mod journal;
mod recovery;
mod summary;
mod task;

pub(super) use batch::{MoveBatch, add_batch};
pub(super) use folder::FolderOutcome;
pub(super) use group::{GroupEnd, Streak, group_end_for_error};
pub(super) use heads::{HeadState, TargetHead, in_parent, target_head};
use journal::load_runs;
pub(in crate::library::organize) use journal::new_request_id;
use journal::{journal_entries, journal_entry, journal_run, journal_wait, plan_entries};
pub(super) use task::{Direction, run_task};

use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeJournalEntry, OrganizeProgressEvent, OrganizeRun, OrganizeRunStatus,
        OrganizeStatusView,
    },
};
use tokio::sync::mpsc::UnboundedSender;

use super::{ActiveRun, OrganizeCloud, OrganizeEntryResult, OrganizeMutationOutcome};
use crate::library::{LibraryService, LibraryStore};
use crate::shared::tasks::TaskScope;

pub(super) struct Runner {
    pub(super) service: Arc<LibraryService>,
    pub(super) store: Arc<dyn LibraryStore>,
    pub(super) cloud: Arc<dyn OrganizeCloud>,
    pub(super) session: String,
    pub(super) epoch: u64,
    pub(super) account: String,
    pub(super) run: OrganizeRun,
}

impl Runner {
    pub(super) fn now(&self) -> i64 {
        self.store.now_ms()
    }

    pub(super) async fn save_entry(&self, entry: &OrganizeJournalEntry) -> Result<(), DomainError> {
        journal_entry(&self.store, &self.account, entry).await
    }

    // reuse-ignore: batched journal save; save_entry persists one journal row
    pub(super) async fn save_entries(
        &self,
        entries: &[OrganizeJournalEntry],
    ) -> Result<(), DomainError> {
        journal_entries(&self.store, &self.account, entries).await
    }

    pub(super) async fn save_run(
        &self,
        status: OrganizeRunStatus,
        error_code: Option<&str>,
        finished_at: Option<i64>,
    ) -> Result<(), DomainError> {
        journal_run(
            &self.store,
            &self.account,
            &self.run.run_id,
            status,
            error_code,
            finished_at,
            self.now(),
        )
        .await
    }

    pub(super) async fn set_wait(
        &self,
        error_code: Option<&str>,
        resume_at: Option<i64>,
        updated_at: i64,
    ) -> Result<(), DomainError> {
        journal_wait(
            &self.store,
            &self.account,
            &self.run.run_id,
            error_code,
            resume_at,
            updated_at,
        )
        .await
    }
}

pub(super) struct Progress {
    service: Arc<LibraryService>,
    events: Option<UnboundedSender<OrganizeProgressEvent>>,
    session_id: String,
    run_id: String,
    undo: bool,
}

impl Progress {
    pub(super) fn new(
        service: Arc<LibraryService>,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
        session_id: &str,
        run_id: &str,
        undo: bool,
    ) -> Self {
        Self {
            service,
            events,
            session_id: session_id.to_owned(),
            run_id: run_id.to_owned(),
            undo,
        }
    }

    // reuse-ignore: progress event builder for the organizer run and undo; both share one event shape
    pub(super) fn emit(
        &mut self,
        status: OrganizeRunStatus,
        entries: &[OrganizeJournalEntry],
        error_code: Option<&str>,
    ) {
        let seq = self.service.organize_state.next_event_seq();
        let Some(tx) = &self.events else {
            return;
        };
        let counts = summary::summarize_counts(entries, self.undo);
        let _ = tx.send(OrganizeProgressEvent {
            session_id: self.session_id.clone(),
            run_id: self.run_id.clone(),
            seq,
            status,
            total: counts.total,
            done: counts.done,
            moved: counts.moved,
            skipped: counts.skipped,
            failed: counts.failed,
            error_code: error_code.map(str::to_owned),
        });
    }
}

pub(super) fn is_rate_limited(error: &DomainError) -> bool {
    matches!(
        error,
        DomainError::RateLimited | DomainError::RateLimitedFor(_)
    )
}

pub(super) fn rate_limit_hint(error: &DomainError) -> Option<u64> {
    match error {
        DomainError::RateLimitedFor(ms) => Some(*ms),
        _ => None,
    }
}

pub(super) fn stops_run_at_once(error: &DomainError) -> bool {
    matches!(
        error,
        DomainError::SessionChanged
            | DomainError::StaleSession
            | DomainError::UploadLimitExceeded
            | DomainError::DestinationUnavailable
            | DomainError::OutcomeUnknown
    )
}

pub(super) fn default_wait_ms(refusals: u32) -> u64 {
    let index = usize::try_from(refusals.saturating_sub(1)).unwrap_or(usize::MAX);
    let waits = crate::limits::LIBRARY_ORGANIZE_RATE_LIMIT_WAIT_MS;
    waits[index.min(waits.len().saturating_sub(1))]
}

pub(super) async fn wait_or_stop(active: &ActiveRun, delay_ms: u64) -> bool {
    if active.stopped() {
        return true;
    }
    let mut rx = active.watch();
    let timer = crate::shared::retry::sleep_for(std::time::Duration::from_millis(delay_ms));
    tokio::pin!(timer);
    if active.stopped() || *rx.borrow() {
        return true;
    }
    tokio::select! {
        _ = &mut timer => active.stopped(),
        _ = rx.changed() => true,
    }
}

// reuse-ignore: batch receipt reconcile; reconcile_request wraps it for one outcome
pub(super) async fn reconcile_request_entries(
    cloud: &Arc<dyn OrganizeCloud>,
    session: &str,
    request_id: &str,
) -> Result<Option<Vec<OrganizeEntryResult>>, DomainError> {
    let receipt = match cloud.pending_receipt(session, request_id).await {
        Ok(receipt) => receipt,
        Err(DomainError::OperationNotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    match cloud.reconcile_mutation(session, &receipt).await {
        Ok(results) => Ok(Some(results)),
        Err(DomainError::OperationNotFound) => Ok(None),
        Err(error) => Err(error),
    }
}

// reuse-ignore: adapt a one-result reconcile list to a single mutation outcome
fn single_outcome(results: Vec<OrganizeEntryResult>) -> OrganizeMutationOutcome {
    let mut results = results.into_iter();
    match (results.next(), results.next()) {
        (Some(result), None) => result.outcome,
        _ => OrganizeMutationOutcome::Unknown,
    }
}

pub(super) async fn reconcile_request(
    cloud: &Arc<dyn OrganizeCloud>,
    session: &str,
    request_id: &str,
) -> Result<Option<OrganizeMutationOutcome>, DomainError> {
    Ok(reconcile_request_entries(cloud, session, request_id)
        .await?
        .map(|results| match single_outcome(results) {
            // A reconciled miss is not done; keep it retryable instead of name_taken.
            OrganizeMutationOutcome::Failed => OrganizeMutationOutcome::Unknown,
            outcome => outcome,
        }))
}

impl LibraryService {
    pub(super) fn latest_run(&self, account: &str) -> Result<Option<OrganizeRun>, DomainError> {
        Ok(self
            .store
            .organize_list_runs(account)?
            .into_iter()
            .max_by(|left, right| {
                left.created_at
                    .cmp(&right.created_at)
                    .then_with(|| left.run_id.cmp(&right.run_id))
            }))
    }

    // reuse-ignore: saves run status and spawns the task before run_task; not the group driver
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn save_and_spawn_run(
        self: &Arc<Self>,
        expected: &str,
        epoch: u64,
        account: &str,
        run_id: &str,
        status: OrganizeRunStatus,
        cloud: Arc<dyn OrganizeCloud>,
        active: Arc<ActiveRun>,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
        direction: Direction,
        loaded: Option<(OrganizeRun, Vec<OrganizeJournalEntry>)>,
    ) -> Result<String, DomainError> {
        let now = self.store.now_ms();
        let saved = journal_run(&self.store, account, run_id, status, None, None, now).await;
        if let Err(error) = saved {
            self.organize_state.clear_active(expected, run_id);
            return Err(error);
        }
        if let Err(error) = self.refence(expected, epoch, account) {
            self.organize_state.clear_active(expected, run_id);
            return Err(error);
        }
        let service = Arc::clone(self);
        let session = expected.to_owned();
        let account_task = account.to_owned();
        let run_task_id = run_id.to_owned();
        let active_task = Arc::clone(&active);
        let task_name = match direction {
            Direction::Forward => "library.organize-run",
            Direction::Undo => "library.organize-undo",
        };
        self.tasks.spawn(task_name, TaskScope::Global, async move {
            run_task(
                service,
                session,
                epoch,
                account_task,
                run_task_id,
                cloud,
                active_task,
                events,
                direction,
                loaded,
            )
            .await;
        });
        Ok(run_id.to_owned())
    }

    // reuse-ignore: organizer run start; actor photo start owns a different job and lifetime
    pub async fn organize_start(
        self: &Arc<Self>,
        expected: &str,
        plan_id: &str,
        selected_rows: Option<Vec<String>>,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> Result<String, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        let cloud = self.organize_state.cloud()?;
        let _gate = self.organize_state.start_gate().await;
        let plan = self
            .organize_state
            .plan(expected, epoch, plan_id, self.store.now_ms())?;
        let store = Arc::clone(&self.store);
        let account_lookup = account.clone();
        let plan_lookup = plan_id.to_owned();
        if let Some(existing) = crate::shared::store_call::store_call(move || {
            store.organize_get_run_for_plan(&account_lookup, &plan_lookup)
        })
        .await?
        {
            return Ok(existing.run_id);
        }
        let latest = self.latest_run(&account)?;
        if latest
            .as_ref()
            .is_some_and(|run| run.status == OrganizeRunStatus::Undoing)
        {
            return Err(DomainError::UndoUnfinished);
        }
        if self.organize_state.active_run(expected).is_some() {
            return Err(DomainError::RequestConflict);
        }
        let now = self.store.now_ms();
        let created_at = latest.map_or(now, |run| now.max(run.created_at.saturating_add(1)));
        let run_id = crate::shared::ids::new_id(
            format!("organize-run:{expected}:{epoch}:{plan_id}:{now}").as_bytes(),
        );
        let entries = plan_entries(&plan, selected_rows.as_deref(), &run_id, now)?;
        let run = OrganizeRun {
            run_id: run_id.clone(),
            plan_id: plan_id.to_owned(),
            status: OrganizeRunStatus::Running,
            destination_id: plan.destination_id.clone(),
            all_together: plan.all_together,
            created_at,
            started_at: now,
            updated_at: now,
            finished_at: None,
            error_code: None,
            resume_at: None,
        };
        self.refence(expected, epoch, &account)?;
        // ORG-12(d): keep the newest finished run and every unfinished one.
        let runs = load_runs(&self.store, &account).await?;
        if let Some(keep) = runs
            .iter()
            .filter(|run| {
                matches!(
                    run.status,
                    OrganizeRunStatus::Done | OrganizeRunStatus::Undone
                )
            })
            .max_by(|left, right| {
                left.updated_at
                    .cmp(&right.updated_at)
                    .then_with(|| left.run_id.cmp(&right.run_id))
            })
            .map(|run| run.run_id.clone())
        {
            let store_prune = Arc::clone(&self.store);
            let account_prune = account.clone();
            crate::shared::store_call::store_call(move || {
                store_prune.organize_prune_finished_runs(&account_prune, &keep)
            })
            .await?;
        }
        let active = self.organize_state.claim_active(expected, &run_id)?;
        let store_insert = Arc::clone(&self.store);
        let account_insert = account.clone();
        let run_insert = run.clone();
        let entries_insert = entries;
        let inserted = crate::shared::store_call::store_call(move || {
            store_insert.organize_insert_run(&account_insert, &run_insert, &entries_insert)
        })
        .await;
        if let Err(error) = inserted {
            self.organize_state.clear_active(expected, &run_id);
            let store_again = Arc::clone(&self.store);
            let account_again = account.clone();
            let plan_again = plan_id.to_owned();
            if let Ok(Some(existing)) = crate::shared::store_call::store_call(move || {
                store_again.organize_get_run_for_plan(&account_again, &plan_again)
            })
            .await
            {
                return Ok(existing.run_id);
            }
            return Err(error);
        }
        let service = Arc::clone(self);
        let session = expected.to_owned();
        let account_task = account.clone();
        let run_task_id = run_id.clone();
        let active_task = Arc::clone(&active);
        self.tasks
            .spawn("library.organize-run", TaskScope::Global, async move {
                run_task(
                    service,
                    session,
                    epoch,
                    account_task,
                    run_task_id,
                    cloud,
                    active_task,
                    events,
                    Direction::Forward,
                    None,
                )
                .await;
            });
        Ok(run_id)
    }

    // reuse-ignore: organizer resume entry; undo is the separate reverse entry point
    pub async fn organize_resume(
        self: &Arc<Self>,
        expected: &str,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> Result<String, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        let cloud = self.organize_state.cloud()?;
        let _gate = self.organize_state.start_gate().await;
        let Some(run) = self.latest_run(&account)?.filter(|run| {
            matches!(
                run.status,
                OrganizeRunStatus::Planned
                    | OrganizeRunStatus::Running
                    | OrganizeRunStatus::Stopped
                    | OrganizeRunStatus::Failed
            )
        }) else {
            return Err(DomainError::OperationNotFound);
        };
        if self.organize_state.active_run(expected).is_some() {
            return Err(DomainError::RequestConflict);
        }
        let run_id = run.run_id.clone();
        let active = self.organize_state.claim_active(expected, &run_id)?;
        self.save_and_spawn_run(
            expected,
            epoch,
            &account,
            &run_id,
            OrganizeRunStatus::Running,
            cloud,
            active,
            events,
            Direction::Forward,
            None,
        )
        .await
    }

    // reuse-ignore: organizer stop flag and journal status; undo is the reverse entry point
    pub fn organize_stop(&self, expected: &str, run_id: Option<&str>) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        if self.organize_state.stop_active(expected, run_id) {
            return Ok(());
        }
        let target = match run_id {
            Some(run_id) => self.store.organize_get_run(&account, run_id)?,
            None => self
                .store
                .organize_list_runs(&account)?
                .into_iter()
                .filter(|run| {
                    matches!(
                        run.status,
                        OrganizeRunStatus::Planned
                            | OrganizeRunStatus::Running
                            | OrganizeRunStatus::Undoing
                    )
                })
                .max_by(|left, right| {
                    left.updated_at
                        .cmp(&right.updated_at)
                        .then_with(|| left.run_id.cmp(&right.run_id))
                }),
        };
        if let Some(run) = target {
            let now = self.store.now_ms();
            match run.status {
                OrganizeRunStatus::Planned | OrganizeRunStatus::Running => {
                    self.store.organize_save_run(
                        &account,
                        &run.run_id,
                        OrganizeRunStatus::Stopped,
                        Some("stopped"),
                        None,
                        now,
                    )?;
                }
                OrganizeRunStatus::Undoing => {
                    self.store.organize_save_run(
                        &account,
                        &run.run_id,
                        OrganizeRunStatus::Undoing,
                        Some("stopped"),
                        None,
                        now,
                    )?;
                }
                _ => {}
            }
        }
        self.refence(expected, epoch, &account)
    }

    /// LIB-B58: read the current organize event sequence number for empty-run status DTOs.
    pub fn organize_event_seq(&self) -> u64 {
        self.organize_state.event_seq()
    }

    // reuse-ignore: organizer status read; undo is the reverse entry point
    pub fn organize_status(
        &self,
        expected: &str,
    ) -> Result<Option<OrganizeStatusView>, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        // LIB-B58: snapshot seq before reading the store so later events always sit above it.
        let seq = self.organize_state.event_seq();
        let chosen = self.latest_run(&account)?;
        let view = match chosen {
            Some(mut run) => {
                let is_active = self.organize_state.active_run(expected).as_deref()
                    == Some(run.run_id.as_str());
                if !is_active {
                    let is_waiting_code =
                        |code: &str| code == "rate_limited" || code.starts_with("rate_limited:");
                    if run.status == OrganizeRunStatus::Running {
                        run.status = OrganizeRunStatus::Stopped;
                        run.resume_at = None;
                        if run.error_code.as_deref().is_none_or(is_waiting_code) {
                            run.error_code = Some("interrupted".to_owned());
                        }
                    } else if run.status == OrganizeRunStatus::Undoing {
                        run.resume_at = None;
                        if run.error_code.as_deref().is_none_or(is_waiting_code) {
                            run.error_code = Some("interrupted".to_owned());
                        }
                    } else if run.error_code.as_deref().is_some_and(is_waiting_code) {
                        run.resume_at = None;
                        run.error_code = Some("interrupted".to_owned());
                    }
                }
                let entries = self.store.organize_list_entries(&account, &run.run_id)?;
                let undo = super::undo::undo_result(&entries);
                let summary = summary::summarize_status(&run, &entries, is_active, &|ids| {
                    self.store.organize_current_entries(&account, ids)
                })?;
                Some(OrganizeStatusView {
                    seq,
                    run,
                    counts: summary.counts,
                    current_name: summary.current_name,
                    can_undo: summary.can_undo,
                    issues: summary.issues,
                    issues_total: summary.issues_total,
                    undo,
                })
            }
            None => None,
        };
        self.refence(expected, epoch, &account)?;
        Ok(view)
    }
}

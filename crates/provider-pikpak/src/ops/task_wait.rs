use mypikpak_core::retry::{PollSpec, PollState, PollTick, run_poller_with_state};
use mypikpak_domain::error::DomainError;

use crate::ops::client::Client;
use crate::transport::{ApiTransport, Sleeper, classify};
use crate::wire::{TaskPhase, TaskWire, decode_task};

const POLL_INITIAL_DELAY_MS: u64 = crate::transport::tuning::POLL_INITIAL_DELAY_MS;
const POLL_MAX_DELAY_MS: u64 = crate::transport::tuning::POLL_MAX_DELAY_MS;
const POLL_TOTAL_BUDGET_MS: u64 = crate::transport::tuning::POLL_TOTAL_BUDGET_MS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskOutcome {
    Completed,
    /// SPC-B02: `Some` is the quota refusal the task's own code field named —
    /// nothing was written, so every caller may settle definitely. `None` is
    /// any other server failure and keeps the caller's own outcome.
    Failed {
        error: Option<DomainError>,
    },
    /// PV-08: the 60 s budget expired before a terminal phase; the caller
    /// must treat the mutation as unknown and reconcile, never replay.
    TimedOut,
    RateLimited(Option<u64>),
}

/// SPC-B02: the quota refusal of a failed task, read only from its code fields.
/// An unrecognized reason keeps the generic task error and logs its shape alone
/// (never the server text).
pub(crate) fn task_failure(wire: &TaskWire) -> Option<DomainError> {
    let codes = wire.reason_codes();
    let refusal = codes.iter().copied().find_map(classify::quota_refusal);
    if refusal.is_none() {
        let fields = codes.len();
        let kinds = wire.reason_field_kinds();
        if fields > 0 || !kinds.is_empty() {
            let kinds = if kinds.is_empty() {
                "none".to_owned()
            } else {
                kinds.join(",")
            };
            crate::diag::record(format!(
                "op=cloud.task code={} reason=unrecognized fields={fields} kinds={kinds}",
                crate::ops::cloud::TASK_ERROR_CODE
            ));
        }
    }
    refusal
}

struct TaskWaitState<'a, T: ApiTransport, S: Sleeper> {
    client: &'a Client<T, S>,
    task_id: &'a str,
    delay: u64,
    elapsed: u64,
    outcome: Option<TaskOutcome>,
    task: Option<TaskWire>,
}

/// PV-08: poll `GET /drive/v1/tasks/{id}` at 300 ms doubling to 5 s within a
/// total 60 s budget on the injected sleeper.
/// PV-15: once a `task_id` exists the write was accepted, so no polling
/// answer ever surfaces as a definite failure. PV-09 rule (review PV2-09):
/// a non-transient answer (e.g. `AuthExpired`, `PermissionDenied`) ends the
/// wait at once as unknown — polling a session the server already rejected
/// is pointless; only transient errors (`NetworkFailed`, `DriveNotFound`)
/// keep consuming budget until the timeout.
pub(crate) async fn wait_for_task<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    task_id: &str,
) -> TaskOutcome {
    wait_for_task_with_wire(client, task_id).await.0
}

// reuse-ignore: waits for one server task on top of run_poller_with_state; wait_for_task is its short form
pub(crate) async fn wait_for_task_with_wire<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    task_id: &str,
) -> (TaskOutcome, Option<TaskWire>) {
    let mut state = TaskWaitState {
        client,
        task_id,
        delay: POLL_INITIAL_DELAY_MS,
        elapsed: 0,
        outcome: None,
        task: None,
    };
    // The poller driver owns stop/cancellation (a dropped future cancels);
    // pacing stays on the injected Sleeper seam so the exact 300 ms..5 s
    // schedule keeps its deterministic test clock.
    let spec = PollSpec::new(0);
    let _ = run_poller_with_state(
        &mut state,
        spec,
        |state: &mut TaskWaitState<'_, T, S>, _poll: PollState| {
            let client = state.client;
            let task_id = state.task_id;
            Box::pin(async move {
                let mut request =
                    crate::ops::client::request("GET", "/drive/v1/tasks", vec![], None);
                request.push_segment(task_id);
                let mut limited = None;
                match client.read_task_poll(request).await {
                    Ok(response) => {
                        let task = decode_task(&response.body).ok();
                        let phase = task.as_ref().and_then(|t| t.phase);
                        if phase == Some(TaskPhase::Complete) {
                            state.outcome = Some(TaskOutcome::Completed);
                            state.task = task;
                            return PollTick::Stop;
                        }
                        if phase == Some(TaskPhase::Error) {
                            state.outcome = Some(TaskOutcome::Failed {
                                error: task.as_ref().and_then(task_failure),
                            });
                            return PollTick::Stop;
                        }
                    }
                    Err(DomainError::NetworkFailed | DomainError::DriveNotFound) => {}
                    Err(DomainError::RateLimitedFor(ms)) => limited = Some(Some(ms)),
                    Err(DomainError::RateLimited) => limited = Some(None),
                    Err(_) => {
                        state.outcome = Some(TaskOutcome::TimedOut);
                        return PollTick::Stop;
                    }
                }
                if state.elapsed >= POLL_TOTAL_BUDGET_MS {
                    state.outcome =
                        Some(limited.map_or(TaskOutcome::TimedOut, TaskOutcome::RateLimited));
                    return PollTick::Stop;
                }
                let remaining = POLL_TOTAL_BUDGET_MS.saturating_sub(state.elapsed);
                let requested = limited.flatten().unwrap_or_default();
                if let Some(hint) = limited
                    && state.delay.max(requested) >= remaining
                {
                    state.outcome = Some(TaskOutcome::RateLimited(hint));
                    return PollTick::Stop;
                }
                let pause = state.delay.max(requested).min(remaining);
                client.sleeper().sleep(pause).await;
                state.elapsed += pause;
                state.delay = (state.delay.saturating_mul(2)).min(POLL_MAX_DELAY_MS);
                PollTick::Active
            })
        },
    )
    .await;
    (state.outcome.unwrap_or(TaskOutcome::TimedOut), state.task)
}

#[cfg(test)]
mod ba18_tests {
    use super::*;
    use crate::transport::{ApiRequest, ApiResponse, TransportFuture};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct RateThenComplete(Arc<AtomicUsize>);
    impl ApiTransport for RateThenComplete {
        fn send<'a>(&'a self, _request: ApiRequest) -> TransportFuture<'a> {
            Box::pin(async move {
                let call = self.0.fetch_add(1, Ordering::SeqCst);
                Ok(if call < 3 {
                    ApiResponse {
                        status: 429,
                        body: serde_json::json!({"error": "rate_limited"}),
                    }
                } else {
                    ApiResponse {
                        status: 200,
                        body: serde_json::json!({"phase": "PHASE_TYPE_COMPLETE"}),
                    }
                })
            })
        }
    }
    struct NoWait;
    impl Sleeper for NoWait {
        fn sleep<'a>(
            &'a self,
            _millis: u64,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
            Box::pin(async {})
        }
    }

    #[tokio::test]
    async fn task_wait_continues_on_rate_limited() {
        let calls = Arc::new(AtomicUsize::new(0));
        let transport = RateThenComplete(calls.clone());
        let client = Client::with_sleeper(transport, NoWait);
        assert_eq!(wait_for_task(&client, "task").await, TaskOutcome::Completed);
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }
}

#[cfg(test)]
mod lib_b45_poll_tests {
    use super::*;
    use crate::transport::{ApiRequest, ApiResponse, TransportFuture};
    use std::sync::Mutex;

    struct Refusal(u64);
    impl ApiTransport for Refusal {
        fn send<'a>(&'a self, _request: ApiRequest) -> TransportFuture<'a> {
            Box::pin(async {
                Ok(ApiResponse {
                    status: 429,
                    body: serde_json::json!({"error": "rate_limited", (crate::http_port::RETRY_AFTER_MS_FIELD): self.0}),
                })
            })
        }
    }

    #[derive(Default)]
    struct Delays(Mutex<Vec<u64>>);
    impl Sleeper for Delays {
        fn sleep(
            &self,
            millis: u64,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
            self.0.lock().unwrap().push(millis);
            Box::pin(async {})
        }
    }

    #[tokio::test]
    async fn lib_b45_task_poll_honors_retry_after_and_reports_rate_limit_at_deadline() {
        let delay = POLL_TOTAL_BUDGET_MS / 2;
        let client = Client::with_sleeper(Refusal(delay), Delays::default());
        assert_eq!(
            wait_for_task(&client, "task").await,
            TaskOutcome::RateLimited(Some(delay))
        );
        assert_eq!(*client.sleeper().0.lock().unwrap(), vec![delay]);
    }
}

use mypikpak_core::retry::{PollSpec, PollState, PollTick, run_poller_with_state};
use mypikpak_domain::error::DomainError;

use crate::ops::client::Client;
use crate::transport::{ApiTransport, Sleeper};
use crate::wire::{TaskPhase, decode_task};

const POLL_INITIAL_DELAY_MS: u64 = crate::transport::tuning::POLL_INITIAL_DELAY_MS;
const POLL_MAX_DELAY_MS: u64 = crate::transport::tuning::POLL_MAX_DELAY_MS;
const POLL_TOTAL_BUDGET_MS: u64 = crate::transport::tuning::POLL_TOTAL_BUDGET_MS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskOutcome {
    Completed,
    Failed,
    /// PV-08: the 60 s budget expired before a terminal phase; the caller
    /// must treat the mutation as unknown and reconcile, never replay.
    TimedOut,
}

struct TaskWaitState<'a, T: ApiTransport, S: Sleeper> {
    client: &'a Client<T, S>,
    task_id: &'a str,
    delay: u64,
    elapsed: u64,
    outcome: Option<TaskOutcome>,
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
    let mut state = TaskWaitState {
        client,
        task_id,
        delay: POLL_INITIAL_DELAY_MS,
        elapsed: 0,
        outcome: None,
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
                match client.read(request).await {
                    Ok(response) => {
                        let phase = decode_task(&response.body).ok().and_then(|t| t.phase);
                        if phase == Some(TaskPhase::Complete) {
                            state.outcome = Some(TaskOutcome::Completed);
                            return PollTick::Stop;
                        }
                        if phase == Some(TaskPhase::Error) {
                            state.outcome = Some(TaskOutcome::Failed);
                            return PollTick::Stop;
                        }
                    }
                    Err(
                        DomainError::NetworkFailed
                        | DomainError::DriveNotFound
                        | DomainError::RateLimited
                        | DomainError::RateLimitedFor(_),
                    ) => {}
                    Err(_) => {
                        state.outcome = Some(TaskOutcome::TimedOut);
                        return PollTick::Stop;
                    }
                }
                if state.elapsed >= POLL_TOTAL_BUDGET_MS {
                    state.outcome = Some(TaskOutcome::TimedOut);
                    return PollTick::Stop;
                }
                let pause = state.delay.min(POLL_TOTAL_BUDGET_MS - state.elapsed);
                client.sleeper().sleep(pause).await;
                state.elapsed += pause;
                state.delay = (state.delay.saturating_mul(2)).min(POLL_MAX_DELAY_MS);
                PollTick::Active
            })
        },
    )
    .await;
    state.outcome.unwrap_or(TaskOutcome::TimedOut)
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

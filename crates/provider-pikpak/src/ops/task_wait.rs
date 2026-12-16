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
    let mut delay = POLL_INITIAL_DELAY_MS;
    let mut elapsed = 0_u64;
    loop {
        let mut request = crate::ops::client::request("GET", "/drive/v1/tasks", vec![], None);
        request.push_segment(task_id);
        match client.read(request).await {
            Ok(response) => {
                let phase = decode_task(&response.body).ok().and_then(|t| t.phase);
                if phase == Some(TaskPhase::Complete) {
                    return TaskOutcome::Completed;
                }
                if phase == Some(TaskPhase::Error) {
                    return TaskOutcome::Failed;
                }
            }
            Err(
                DomainError::NetworkFailed | DomainError::DriveNotFound | DomainError::RateLimited,
            ) => {}
            Err(_) => return TaskOutcome::TimedOut,
        }
        if elapsed >= POLL_TOTAL_BUDGET_MS {
            return TaskOutcome::TimedOut;
        }
        let pause = delay.min(POLL_TOTAL_BUDGET_MS - elapsed);
        client.sleeper().sleep(pause).await;
        elapsed += pause;
        delay = (delay * 2).min(POLL_MAX_DELAY_MS);
    }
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

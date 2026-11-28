use mypikpak_domain::error::DomainError;

use crate::ops::client::Client;
use crate::transport::{ApiTransport, Sleeper};
use crate::wire::{TaskPhase, decode_task};

const POLL_INITIAL_DELAY_MS: u64 = 300;
const POLL_MAX_DELAY_MS: u64 = 5_000;
const POLL_TOTAL_BUDGET_MS: u64 = 60_000;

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
            Err(DomainError::NetworkFailed | DomainError::DriveNotFound) => {}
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

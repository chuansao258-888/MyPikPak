//! Public task facade (P2R-01): the BE-R4 registry, scopes, pollers and
//! handles from `shared`.

pub use crate::shared::tasks::{
    AccountFence, AccountTransition, NextDelay, PollFuture, PollOutcome, PollSpec, PollState,
    PollTick, StopPredicate, TaskHandle, TaskRegistry, TaskScope, WithTasks, join_spawn,
    run_poller, run_poller_with_state, spawn_blocking,
};
pub use tokio::task::{AbortHandle, JoinHandle};

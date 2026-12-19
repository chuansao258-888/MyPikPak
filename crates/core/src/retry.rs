//! Public retry facade (P2R-01): the BE-R2 executor, its policy types and the
//! poller drivers from `shared`.

pub use crate::shared::retry::{
    RetryFuture, Sleeper, TokioSleeper, pump_for, run_retry, sleep_blocking, sleep_for, sleep_ms,
};
pub use crate::shared::tasks::{
    NextDelay, PollFuture, PollOutcome, PollSpec, PollState, PollTick, StopPredicate, run_poller,
    run_poller_with_state,
};
pub use mypikpak_domain::retry::{RetryPolicy, next_delay_ms, should_retry};

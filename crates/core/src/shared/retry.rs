//! Bounded request-retry executor (BE-R2). Loops with external stop conditions
//! are BE-R4 pollers in `shared::tasks`, never this module.

use std::{future::Future, pin::Pin, time::Duration};

use mypikpak_domain::{
    http::HttpClass,
    retry::{RetryPolicy, next_delay_ms, should_retry},
};

/// Injected wait seam so deterministic tests use a manual sleeper.
pub trait Sleeper: Send + Sync {
    fn sleep<'a>(&'a self, delay_ms: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TokioSleeper;

impl Sleeper for TokioSleeper {
    #[allow(clippy::disallowed_methods, reason = "BE-R2 entry point")]
    fn sleep<'a>(&'a self, delay_ms: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        })
    }
}

pub type RetryFuture<'a, T, E> = Pin<Box<dyn Future<Output = Result<T, E>> + Send + 'a>>;

/// Poller wait helper used by `shared::tasks` so its driver loops keep every
/// sleep call in this entry module.
#[allow(clippy::disallowed_methods, reason = "BE-R2 entry point")]
pub async fn sleep_ms(delay_ms: u64) {
    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
}

/// Timer construction for call sites that need the concrete `Sleep` type
/// (BE-R2): keeps `tokio::time::sleep` in this entry module.
#[allow(clippy::disallowed_methods, reason = "BE-R2 entry point")]
pub fn sleep_for(delay: Duration) -> tokio::time::Sleep {
    tokio::time::sleep(delay)
}

/// Synchronous wait for blocking thread owners (BE-R2): keeps
/// `std::thread::sleep` in this entry module.
#[allow(clippy::disallowed_methods, reason = "BE-R2 entry point")]
pub fn sleep_blocking(delay: Duration) {
    std::thread::sleep(delay);
}

/// Synchronous bounded pump (BE-R2): runs `pump` once per `interval` until
/// `budget` elapses. Keeps `park_timeout` and `Instant::now` in this entry.
#[allow(clippy::disallowed_methods, reason = "BE-R2 entry point")]
pub fn pump_for(budget: Duration, interval: Duration, mut pump: impl FnMut()) {
    let until = crate::shared::clock::monotonic_now() + budget;
    while crate::shared::clock::monotonic_now() < until {
        pump();
        std::thread::park_timeout(interval);
    }
}

// reuse-ignore: async bounded retry executor; it already delegates delay math to domain::retry::next_delay_ms rather than duplicating it
/// Runs `op` until it succeeds, a non-retryable class is returned, or the
/// policy budget is exhausted. `HttpClass::AmbiguousWrite` never retries
/// automatically (ERR-03); `write` makes plain `Retryable` non-retryable too.
pub async fn run_retry<T, E, S, F, Classify>(
    policy: &RetryPolicy,
    write: bool,
    sleeper: &dyn Sleeper,
    state: &mut S,
    mut op: F,
    classify: Classify,
) -> Result<T, E>
where
    S: Send + ?Sized,
    F: for<'a> FnMut(&'a mut S) -> RetryFuture<'a, T, E> + Send + Sync,
    Classify: Fn(&E) -> HttpClass + Send + Sync,
{
    let mut attempt: u32 = 0;
    loop {
        match op(state).await {
            Ok(value) => return Ok(value),
            Err(error) => {
                let class = classify(&error);
                if !should_retry(&class, write) {
                    return Err(error);
                }
                let retry_after_ms = match class {
                    HttpClass::Retryable { retry_after_ms }
                    | HttpClass::RateLimited { retry_after_ms } => retry_after_ms,
                    _ => None,
                };
                let Some(delay) = next_delay_ms(policy, attempt, retry_after_ms) else {
                    return Err(error);
                };
                if delay > 0 {
                    sleeper.sleep(delay).await;
                }
                attempt = attempt.saturating_add(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::sync::lock;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct RecordingSleeper {
        sleeps: Arc<Mutex<Vec<u64>>>,
    }

    impl Sleeper for RecordingSleeper {
        fn sleep<'a>(&'a self, delay_ms: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            lock(&self.sleeps).push(delay_ms);
            Box::pin(async {})
        }
    }

    fn policy(max_attempts: u32, initial_delay_ms: u64, max_delay_ms: u64) -> RetryPolicy {
        RetryPolicy {
            max_attempts,
            initial_delay_ms,
            max_delay_ms,
            multiplier_x10: 20,
            jitter: false,
            honor_retry_after: true,
        }
    }

    #[tokio::test]
    async fn run_retry_bounded_attempts_and_retry_after() {
        let sleeper = RecordingSleeper::default();
        let mut calls = 0u32;
        let result: Result<(), ()> = run_retry(
            &policy(3, 100, 5_000),
            false,
            &sleeper,
            &mut calls,
            (|count: &mut u32| {
                *count += 1;
                Box::pin(async { Err(()) })
            }) as fn(&mut u32) -> RetryFuture<'_, (), ()>,
            |_| HttpClass::RateLimited {
                retry_after_ms: Some(700),
            },
        )
        .await;
        assert!(result.is_err());
        assert_eq!(calls, 3);
        assert_eq!(*lock(&sleeper.sleeps), vec![700, 700]);

        let bounded = RecordingSleeper::default();
        let mut bounded_calls = 0u32;
        let result: Result<(), ()> = run_retry(
            &policy(4, 100, 5_000),
            false,
            &bounded,
            &mut bounded_calls,
            (|count: &mut u32| {
                *count += 1;
                Box::pin(async { Err(()) })
            }) as fn(&mut u32) -> RetryFuture<'_, (), ()>,
            |_| HttpClass::Retryable {
                retry_after_ms: None,
            },
        )
        .await;
        assert!(result.is_err());
        assert_eq!(bounded_calls, 4);
        assert_eq!(*lock(&bounded.sleeps), vec![100, 200, 400]);

        let ok_sleeper = RecordingSleeper::default();
        let mut ok_calls = 0u32;
        let result: Result<u32, ()> = run_retry(
            &policy(3, 100, 5_000),
            false,
            &ok_sleeper,
            &mut ok_calls,
            |count: &mut u32| {
                *count += 1;
                let value = *count;
                Box::pin(async move { if value < 2 { Err(()) } else { Ok(7) } })
            },
            |_| HttpClass::RateLimited {
                retry_after_ms: None,
            },
        )
        .await;
        assert_eq!(result, Ok(7));
        assert_eq!(ok_calls, 2);
        assert_eq!(*lock(&ok_sleeper.sleeps), vec![100]);
    }

    #[tokio::test]
    async fn run_retry_ambiguous_write_never_retries() {
        let sleeper = RecordingSleeper::default();
        let mut calls = 0u32;
        let result: Result<(), &'static str> = run_retry(
            &policy(5, 100, 5_000),
            true,
            &sleeper,
            &mut calls,
            |count: &mut u32| {
                *count += 1;
                Box::pin(async { Err("ambiguous") })
            },
            |_| HttpClass::AmbiguousWrite,
        )
        .await;
        assert_eq!(result, Err("ambiguous"));
        assert_eq!(calls, 1);
        assert!(lock(&sleeper.sleeps).is_empty());

        let mut retryable_calls = 0u32;
        let result: Result<(), &'static str> = run_retry(
            &policy(5, 100, 5_000),
            true,
            &sleeper,
            &mut retryable_calls,
            |count: &mut u32| {
                *count += 1;
                Box::pin(async { Err("write") })
            },
            |_| HttpClass::Retryable {
                retry_after_ms: None,
            },
        )
        .await;
        assert_eq!(result, Err("write"));
        assert_eq!(retryable_calls, 1);
    }
}

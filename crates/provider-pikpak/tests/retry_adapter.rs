#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::{future::Future, pin::Pin};

use mypikpak_core::{
    retry::{RetryFuture, RetryPolicy, run_retry},
    sync::lock,
};
use mypikpak_domain::http::HttpClass;
use mypikpak_provider_pikpak::transport::{Sleeper, sleeper::CoreRetrySleeper};

struct RecordingSleeper {
    sleeps: std::sync::Mutex<Vec<u64>>,
}

impl RecordingSleeper {
    fn new() -> Self {
        Self {
            sleeps: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl Sleeper for RecordingSleeper {
    fn sleep<'a>(&'a self, millis: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        lock(&self.sleeps).push(millis);
        Box::pin(async {})
    }
}

fn policy(max_attempts: u32) -> RetryPolicy {
    RetryPolicy {
        max_attempts,
        initial_delay_ms: 100,
        max_delay_ms: 5_000,
        multiplier_x10: 20,
        jitter: false,
        honor_retry_after: true,
    }
}

#[tokio::test]
async fn provider_sleeper_adapter_drives_core_run_retry() {
    let sleeper = RecordingSleeper::new();
    let adapter = CoreRetrySleeper::new(&sleeper);
    let mut attempts = 0u32;
    let result: Result<(), ()> = run_retry(
        &policy(4),
        false,
        &adapter,
        &mut attempts,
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
    assert_eq!(attempts, 4);
    assert_eq!(*lock(&sleeper.sleeps), vec![100, 200, 400]);

    let ok_sleeper = RecordingSleeper::new();
    let ok_adapter = CoreRetrySleeper::new(&ok_sleeper);
    let mut ok_attempts = 0u32;
    let result: Result<u32, ()> = run_retry(
        &policy(3),
        false,
        &ok_adapter,
        &mut ok_attempts,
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
    assert_eq!(ok_attempts, 2);
    assert_eq!(*lock(&ok_sleeper.sleeps), vec![100]);
}

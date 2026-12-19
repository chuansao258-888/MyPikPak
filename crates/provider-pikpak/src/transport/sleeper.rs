//! Adapter from the provider's injected `transport::Sleeper` to the core
//! retry executor's `mypikpak_core::retry::Sleeper` (P2R-01).

use std::{future::Future, pin::Pin, time::Duration};

use mypikpak_core::retry::Sleeper as CoreSleeper;

use super::Sleeper;

/// Default provider sleeper backed by tokio's timer (BE-R2 entry).
pub struct TokioSleeper;

impl Sleeper for TokioSleeper {
    #[allow(clippy::disallowed_methods, reason = "BE-R2 entry point")]
    fn sleep<'a>(&'a self, millis: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(tokio::time::sleep(Duration::from_millis(millis)))
    }
}

/// Borrows an injected provider [`Sleeper`] and implements the core retry
/// executor's `Sleeper` trait by delegating every wait to it.
#[derive(Clone, Copy, Debug)]
pub struct CoreRetrySleeper<'a, S: Sleeper + ?Sized>(&'a S);

impl<'a, S: Sleeper + ?Sized> CoreRetrySleeper<'a, S> {
    pub fn new(sleeper: &'a S) -> Self {
        Self(sleeper)
    }
}

impl<S: Sleeper + ?Sized> CoreSleeper for CoreRetrySleeper<'_, S> {
    fn sleep<'a>(&'a self, delay_ms: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        let inner: &'a S = self.0;
        inner.sleep(delay_ms)
    }
}

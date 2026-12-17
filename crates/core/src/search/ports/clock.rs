use std::future::Future;

/// Wall-clock UTC epoch millisecond seam for persisted timestamps and server
/// comparisons, plus a monotonic millisecond/sleep seam for in-process
/// throttles and retries (TEST-01).
pub trait SearchClock: Send + Sync {
    /// Wall-clock UTC epoch milliseconds.
    fn now_ms(&self) -> i64;

    /// Monotonic milliseconds for in-process durations/throttles.
    /// Defaults to `now_ms()` so deterministic fake clocks advance both.
    fn monotonic_ms(&self) -> i64 {
        self.now_ms()
    }

    fn sleep(&self, ms: u32) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            crate::shared::retry::sleep_for(std::time::Duration::from_millis(u64::from(ms))).await;
        })
    }
}

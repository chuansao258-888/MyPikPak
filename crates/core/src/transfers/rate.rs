use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use tokio::sync::Notify;

use super::{
    ports::Clock,
    state::{MAX_BURST_BYTES, MIN_BURST_BYTES},
};

struct Inner {
    rate: u64,
    milli_tokens: u128,
    last_refill_ms: u64,
    next_ticket: u64,
    waiters: VecDeque<u64>,
}

/// Shared token bucket for all download workers. `rate == 0` means unlimited.
pub struct RateLimiter {
    clock: Arc<dyn Clock>,
    inner: Mutex<Inner>,
    notify: Notify,
}

struct WaiterGuard<'a> {
    limiter: &'a RateLimiter,
    ticket: u64,
    armed: bool,
}

impl Drop for WaiterGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut inner = crate::shared::sync::lock(&self.limiter.inner);
            inner.waiters.retain(|ticket| *ticket != self.ticket);
            drop(inner);
            self.limiter.notify.notify_waiters();
        }
    }
}

impl RateLimiter {
    pub fn new(clock: Arc<dyn Clock>, rate: u64) -> Self {
        let now = clock.now_ms();
        Self {
            clock,
            inner: Mutex::new(Inner {
                rate,
                milli_tokens: u128::from(Self::capacity(rate)) * 1000,
                last_refill_ms: now,
                next_ticket: 0,
                waiters: VecDeque::new(),
            }),
            notify: Notify::new(),
        }
    }

    fn capacity(rate: u64) -> u64 {
        rate.clamp(MIN_BURST_BYTES, MAX_BURST_BYTES)
    }

    fn refill(inner: &mut Inner, now_ms: u64) {
        let elapsed = now_ms.saturating_sub(inner.last_refill_ms);
        let gained = u128::from(inner.rate) * u128::from(elapsed);
        let capacity = u128::from(Self::capacity(inner.rate)) * 1000;
        inner.milli_tokens = capacity.min(inner.milli_tokens.saturating_add(gained));
        inner.last_refill_ms = now_ms;
    }

    pub fn set_rate(&self, rate: u64) {
        let now = self.clock.now_ms();
        let mut inner = crate::shared::sync::lock(&self.inner);
        Self::refill(&mut inner, now);
        inner.rate = rate;
        inner.milli_tokens = inner
            .milli_tokens
            .min(u128::from(Self::capacity(rate)) * 1000);
        drop(inner);
        self.notify.notify_waiters();
    }

    /// Grants `min(n, capacity)` bytes, waiting in FIFO order. Dropping the
    /// future cancels the wait without consuming tokens.
    pub async fn acquire(&self, n: u64) -> u64 {
        if n == 0 {
            return 0;
        }
        let ticket = {
            let mut inner = crate::shared::sync::lock(&self.inner);
            if inner.rate == 0 {
                return n;
            }
            let ticket = inner.next_ticket;
            inner.next_ticket += 1;
            inner.waiters.push_back(ticket);
            ticket
        };
        let mut guard = WaiterGuard {
            limiter: self,
            ticket,
            armed: true,
        };
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let deadline = {
                let mut inner = crate::shared::sync::lock(&self.inner);
                if inner.rate == 0 {
                    inner.waiters.retain(|queued| *queued != ticket);
                    guard.armed = false;
                    self.notify.notify_waiters();
                    return n;
                }
                let now = self.clock.now_ms();
                Self::refill(&mut inner, now);
                let grant = n.min(Self::capacity(inner.rate));
                let cost = u128::from(grant) * 1000;
                if inner.waiters.front() != Some(&ticket) {
                    None
                } else if inner.milli_tokens >= cost {
                    inner.milli_tokens -= cost;
                    inner.waiters.pop_front();
                    guard.armed = false;
                    drop(inner);
                    self.notify.notify_waiters();
                    return grant;
                } else {
                    let deficit = cost - inner.milli_tokens;
                    let wait = deficit.div_ceil(u128::from(inner.rate)) as u64;
                    Some(now.saturating_add(wait))
                }
            };
            // Every wake-up rechecks the current budget before granting.
            self.wait_for_budget(deadline, &mut notified).await;
        }
    }

    async fn wait_for_budget(
        &self,
        deadline: Option<u64>,
        notified: &mut std::pin::Pin<&mut tokio::sync::futures::Notified<'_>>,
    ) {
        if let Some(deadline) = deadline {
            tokio::select! {
                _ = self.clock.sleep_until(deadline) => {}
                _ = notified.as_mut() => {}
            }
        } else {
            notified.as_mut().await;
        }
    }
}

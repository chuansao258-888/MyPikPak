use crate::{
    library::ports::StepTime,
    shared::{clock::monotonic_now, sync::lock},
};
use std::{
    future::{Future, poll_fn},
    sync::{Arc, Mutex, Weak},
    task::Poll,
    time::Duration,
};

pub(in crate::library::scrape) struct ItemBudget {
    owner: Arc<()>,
    state: Mutex<Elapsed>,
}

struct Elapsed {
    spent: Duration,
    since: tokio::time::Instant,
    waits: usize,
}

impl ItemBudget {
    pub(in crate::library::scrape) fn new() -> Self {
        Self {
            owner: Arc::new(()),
            state: Mutex::new(Elapsed {
                spent: Duration::ZERO,
                since: monotonic_now(),
                waits: 0,
            }),
        }
    }

    pub(in crate::library::scrape) fn owner(&self) -> Weak<()> {
        Arc::downgrade(&self.owner)
    }

    pub(in crate::library::scrape) fn pause(&self) -> LaneWait<'_> {
        let mut elapsed = lock(&self.state);
        if elapsed.waits == 0 {
            let active = elapsed.since.elapsed();
            elapsed.spent += active;
        }
        elapsed.waits += 1;
        LaneWait(self)
    }

    pub(in crate::library::scrape) async fn run<T>(
        &self,
        work: impl Future<Output = T>,
    ) -> Option<T> {
        self.run_until(
            Duration::from_millis(crate::limits::SCRAPE_ITEM_BUDGET_MS),
            work,
        )
        .await
    }

    pub(in crate::library::scrape) async fn cover<T>(
        &self,
        work: impl Future<Output = T>,
    ) -> Option<T> {
        self.run_until(self.active() + cover_duration(), work).await
    }

    /// SRC-M1: one step within its time; `None` when the time is over.
    pub(in crate::library::scrape) async fn step<T>(
        &self,
        time: StepTime,
        work: impl Future<Output = T>,
    ) -> Option<T> {
        let start = match time {
            StepTime::Share(_) => self.active(),
            StepTime::Leaves(_) => Duration::ZERO,
        };
        self.run_until(start + step_duration(time), work).await
    }

    /// The time spent so far, waits for a lane not counted.
    fn active(&self) -> Duration {
        let state = lock(&self.state);
        state.spent
            + if state.waits == 0 {
                state.since.elapsed()
            } else {
                Duration::ZERO
            }
    }

    async fn run_until<T>(&self, limit: Duration, work: impl Future<Output = T>) -> Option<T> {
        let mut work = std::pin::pin!(work);
        let mut timer = std::pin::pin!(tokio::time::sleep_until(monotonic_now()));
        poll_fn(|cx| {
            if let Poll::Ready(value) = work.as_mut().poll(cx) {
                return Poll::Ready(Some(value));
            }
            let elapsed = lock(&self.state);
            let remaining = limit.saturating_sub(elapsed.spent);
            if remaining.is_zero() {
                return Poll::Ready(None);
            }
            if elapsed.waits > 0 {
                return Poll::Pending;
            }
            timer.as_mut().reset(elapsed.since + remaining);
            if timer.as_mut().poll(cx).is_ready() {
                return Poll::Ready(None);
            }
            Poll::Pending
        })
        .await
    }
}

pub(in crate::library::scrape) struct LaneWait<'a>(&'a ItemBudget);
impl Drop for LaneWait<'_> {
    fn drop(&mut self) {
        let mut elapsed = lock(&self.0.state);
        elapsed.waits -= 1;
        if elapsed.waits == 0 {
            elapsed.since = monotonic_now();
        }
    }
}

pub(in crate::library) fn cover_duration() -> Duration {
    Duration::from_millis(crate::limits::SCRAPE_COVER_PROBE_BUDGET_MS)
}

pub(in crate::library) fn step_duration(time: StepTime) -> Duration {
    Duration::from_millis(match time {
        StepTime::Share(ms) => ms,
        StepTime::Leaves(ms) => crate::limits::SCRAPE_ITEM_BUDGET_MS.saturating_sub(ms),
    })
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

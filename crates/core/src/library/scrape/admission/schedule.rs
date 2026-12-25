use crate::library::ports::Site;
use std::{
    future::{Future, poll_fn},
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    task::{Context, Poll},
};

#[derive(Clone, Default)]
pub(crate) struct Primary(Arc<AtomicBool>);

impl Primary {
    pub(crate) fn done(&self) {
        self.0.store(true, Relaxed);
    }
}

struct Open<F> {
    route: Option<Site>,
    primary: Primary,
    work: Pin<Box<F>>,
}

// reuse-ignore: scrape admission drives its own read/wake pump; transfer engine's pump is unrelated.
pub(crate) trait Pump {
    /// Polls queue wake-ups and store reads; true when anything changed.
    // reuse-ignore: scrape admission read/wake pump, not the transfer engine pump.
    fn pump(&mut self, cx: &mut Context<'_>) -> bool;
    // reuse-ignore: pump reports whether its wake channel closed; unrelated to other closed helpers.
    fn closed(&self) -> bool;
}

/// LIB-B33b: admission pulls the next work each time a slot is free.
// reuse-ignore: pulls queued works from the job queue; unrelated to the worker pump closed helper.
pub(crate) async fn run_pull<T, F, P, I>(pump: &mut I, mut next: P, start: impl Fn(T, Primary) -> F)
where
    F: Future<Output = ()>,
    P: FnMut(&[Option<Site>]) -> Option<(Option<Site>, T)>,
    I: Pump,
{
    let max = crate::limits::LIBRARY_SCRAPE_OPEN_WORKS;
    let mut open: Vec<Open<F>> = Vec::with_capacity(max);
    poll_fn(|cx| {
        loop {
            let mut ended = false;
            open.retain_mut(|work| {
                let pending = work.work.as_mut().poll(cx).is_pending();
                if !pending {
                    ended = true;
                }
                pending
            });
            let changed = pump.pump(cx);
            let mut admitted = false;
            while open.len() < max {
                let busy: Vec<Option<Site>> = open
                    .iter()
                    .filter(|work| !work.primary.0.load(Relaxed))
                    .map(|work| work.route)
                    .collect();
                let Some((route, work)) = next(&busy) else {
                    break;
                };
                let primary = Primary::default();
                open.push(Open {
                    route,
                    work: Box::pin(start(work, primary.clone())),
                    primary,
                });
                admitted = true;
            }
            if pump.closed() && open.is_empty() {
                return Poll::Ready(());
            }
            if !ended && !changed && !admitted {
                return Poll::Pending;
            }
        }
    })
    .await;
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

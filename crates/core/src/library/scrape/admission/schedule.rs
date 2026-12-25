use crate::library::ports::Site;
use std::{
    future::{Future, poll_fn},
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    task::Poll,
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

// reuse-ignore: this admits works per site; run_until measures the active time of one work.
pub(crate) async fn run<T, F>(
    pending: impl IntoIterator<Item = (Option<Site>, T)>,
    start: impl Fn(T, Primary) -> F,
) where
    F: Future<Output = ()>,
{
    let mut pending: Vec<_> = pending.into_iter().collect();
    let mut open: Vec<Open<F>> = Vec::with_capacity(crate::limits::LIBRARY_SCRAPE_OPEN_WORKS);
    poll_fn(|cx| {
        loop {
            open.retain_mut(|work| work.work.as_mut().poll(cx).is_pending());
            if open.len() == crate::limits::LIBRARY_SCRAPE_OPEN_WORKS {
                return Poll::Pending;
            }
            let ready = pending.iter().position(|(route, _)| {
                !open
                    .iter()
                    .any(|work| work.route == *route && !work.primary.0.load(Relaxed))
            });
            let Some(index) = ready else {
                return if open.is_empty() {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                };
            };
            let (route, work) = pending.remove(index);
            let primary = Primary::default();
            open.push(Open {
                route,
                work: Box::pin(start(work, primary.clone())),
                primary,
            });
        }
    })
    .await
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

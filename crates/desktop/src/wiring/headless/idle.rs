//! Idle-end decisions, independent of the event loop and clock.

use std::sync::Arc;
use std::time::Duration;

use super::{BusyGauge, HEADLESS_IDLE_END};

/// Tracks idle time and the work sources that keep a hidden app alive.
pub struct IdleEnd {
    gauges: Vec<Arc<dyn BusyGauge>>,
    idle_since: Duration,
    shown: bool,
    ending: bool,
}

impl IdleEnd {
    pub fn new(now: Duration, shown: bool) -> Self {
        Self {
            gauges: Vec::new(),
            idle_since: now,
            shown,
            ending: false,
        }
    }

    pub fn register_gauge(&mut self, gauge: Arc<dyn BusyGauge>) {
        self.gauges.push(gauge);
    }

    pub fn shown(&mut self) {
        self.shown = true;
        self.ending = false;
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }

    pub fn second_launch(&mut self, now: Duration) {
        self.ending = false;
        self.idle_since = now;
    }

    pub fn poll(&mut self, now: Duration) -> bool {
        if self.shown {
            return false;
        }
        if self.gauges.iter().any(|gauge| gauge.work_under_way() != 0) {
            self.idle_since = now;
            self.ending = false;
            return false;
        }
        self.ending = now.saturating_sub(self.idle_since) >= HEADLESS_IDLE_END;
        self.ending
    }

    /// Recheck after acceptance has stopped and before releasing the lock.
    pub fn finish(&mut self, now: Duration) -> bool {
        self.ending && self.poll(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Gauge(AtomicUsize);
    impl BusyGauge for Gauge {
        fn work_under_way(&self) -> usize {
            self.0.load(Ordering::Relaxed)
        }
    }

    #[test]
    fn cli_r5_an_idle_hidden_app_ends_after_the_time() {
        let mut idle = IdleEnd::new(Duration::ZERO, false);
        assert!(!idle.poll(HEADLESS_IDLE_END - Duration::from_millis(1)));
        assert!(idle.poll(HEADLESS_IDLE_END));
    }

    #[test]
    fn cli_r5_work_starts_the_time_anew() {
        let mut idle = IdleEnd::new(Duration::ZERO, false);
        let gauge = Arc::new(Gauge(AtomicUsize::new(1)));
        idle.register_gauge(gauge.clone());
        assert!(!idle.poll(HEADLESS_IDLE_END));
        gauge.0.store(0, Ordering::Relaxed);
        assert!(!idle.poll(HEADLESS_IDLE_END + Duration::from_millis(1)));
        assert!(idle.poll(HEADLESS_IDLE_END * 2));
    }

    #[test]
    fn cli_r5_a_shown_app_never_ends_by_itself() {
        let mut idle = IdleEnd::new(Duration::ZERO, false);
        idle.shown();
        assert!(!idle.poll(HEADLESS_IDLE_END * 2));
    }

    #[test]
    fn cli_r5_work_that_comes_in_while_ending_calls_it_off() {
        let mut idle = IdleEnd::new(Duration::ZERO, false);
        let gauge = Arc::new(Gauge(AtomicUsize::new(0)));
        idle.register_gauge(gauge.clone());
        assert!(idle.poll(HEADLESS_IDLE_END));
        gauge.0.store(1, Ordering::Relaxed);
        assert!(!idle.finish(HEADLESS_IDLE_END));
    }

    #[test]
    fn cli_r5_a_second_launch_calls_the_end_off() {
        let mut idle = IdleEnd::new(Duration::ZERO, false);
        assert!(idle.poll(HEADLESS_IDLE_END));
        idle.second_launch(HEADLESS_IDLE_END);
        assert!(!idle.finish(HEADLESS_IDLE_END));
    }
}

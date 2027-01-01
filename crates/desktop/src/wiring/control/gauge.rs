//! CLI-R5: counts open control connections and requests under way.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};

use crate::limits::CONTROL_JOB_KEEP;
use crate::wiring::headless::BusyGauge;

/// Tracks active control-pipe connections and in-flight requests as one count.
#[derive(Default)]
pub struct ControlGauge {
    count: AtomicUsize,
    jobs: Mutex<HashMap<String, Instant>>,
}

impl ControlGauge {
    // reuse-ignore: constructs the control-pipe busy gauge
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            count: AtomicUsize::new(0),
            jobs: Mutex::new(HashMap::new()),
        })
    }

    /// Marks one open connection as active until the returned guard is dropped.
    // reuse-ignore: counts one open CLI connection on the busy gauge
    pub fn enter_connection(self: &Arc<Self>) -> ControlWorkGuard {
        self.enter()
    }

    /// Marks one request as under way until the returned guard is dropped.
    // reuse-ignore: counts one in-flight CLI request on the busy gauge
    pub fn enter_request(self: &Arc<Self>) -> ControlWorkGuard {
        self.enter()
    }

    // reuse-ignore: increments the control-pipe busy count
    fn enter(self: &Arc<Self>) -> ControlWorkGuard {
        self.count.fetch_add(1, Ordering::AcqRel);
        ControlWorkGuard {
            gauge: Arc::clone(self),
        }
    }

    /// Refreshes the lifetime of a scrape job or organize plan.
    pub fn keep_job(&self, id: &str) {
        self.keep_job_at(id, crate::wiring::monotonic_now());
    }

    fn keep_job_at(&self, id: &str, now: Instant) {
        let mut jobs = self.jobs.lock().unwrap_or_else(|error| error.into_inner());
        jobs.insert(id.to_owned(), now);
    }

    fn jobs_at(&self, now: Instant) -> usize {
        let mut jobs = self.jobs.lock().unwrap_or_else(|error| error.into_inner());
        jobs.retain(|_, last_used| now.saturating_duration_since(*last_used) < CONTROL_JOB_KEEP);
        jobs.len()
    }
}

impl BusyGauge for ControlGauge {
    // reuse-ignore: BusyGauge count of control-pipe connections and requests
    fn work_under_way(&self) -> usize {
        self.count.load(Ordering::Acquire) + self.jobs_at(crate::wiring::monotonic_now())
    }
}

/// RAII guard for one connection or one in-flight request.
pub struct ControlWorkGuard {
    gauge: Arc<ControlGauge>,
}

impl Drop for ControlWorkGuard {
    // reuse-ignore: decrements the control-pipe busy count; other Drop impls release unrelated resources
    fn drop(&mut self) {
        self.gauge.count.fetch_sub(1, Ordering::AcqRel);
    }
}

static PROCESS_GAUGE: OnceLock<Arc<ControlGauge>> = OnceLock::new();

/// Process-wide gauge for the control pipe.
// reuse-ignore: process-wide control-pipe busy gauge
pub fn busy_gauge() -> Arc<ControlGauge> {
    Arc::clone(PROCESS_GAUGE.get_or_init(ControlGauge::new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_r5_connections_and_requests_count_as_work() {
        let gauge = ControlGauge::new();
        assert_eq!(gauge.work_under_way(), 0);

        let conn = gauge.enter_connection();
        assert_eq!(gauge.work_under_way(), 1);

        let req_a = gauge.enter_request();
        let req_b = gauge.enter_request();
        assert_eq!(gauge.work_under_way(), 3);

        // Even after the connection ends, a request still running keeps the app busy.
        drop(conn);
        assert_eq!(gauge.work_under_way(), 2);

        drop(req_a);
        assert_eq!(gauge.work_under_way(), 1);

        drop(req_b);
        assert_eq!(gauge.work_under_way(), 0);
    }

    #[test]
    fn cli_r5_an_open_job_keeps_the_app() {
        let gauge = ControlGauge::new();
        let now = crate::wiring::monotonic_now();
        gauge.keep_job_at("job", now);
        gauge.keep_job_at("other", now);
        assert_eq!(gauge.work_under_way(), 2);
        gauge.keep_job_at("job", now);
        assert_eq!(gauge.work_under_way(), 2);
        assert_eq!(gauge.jobs_at(now + CONTROL_JOB_KEEP), 0);
        gauge.keep_job_at("job", now);
        assert_eq!(gauge.work_under_way(), 1);
        gauge.keep_job_at("job", now + CONTROL_JOB_KEEP / 2);
        assert_eq!(gauge.jobs_at(now + CONTROL_JOB_KEEP), 1);
        assert_eq!(
            gauge.jobs_at(now + CONTROL_JOB_KEEP + CONTROL_JOB_KEEP / 2),
            0
        );
    }
}

//! QR-D1/QR-D5 store watch: measures every store job and records slow ones into a
//! bounded ring drained by the desktop wiring.

use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use mypikpak_core::bounded_ring::BoundedRing;
use mypikpak_domain::limits;

use super::StoreLane;

static RING: BoundedRing = BoundedRing::new(limits::STORE_WRITER_WATCH_CAP);

// reuse-ignore: writer-watch ring drain is storage-specific; the subtitle worker drain owns a different queue
pub(crate) fn drain() -> Vec<String> {
    RING.drain()
}

/// The source site of a queued writer job (`file_name:line` at log time).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CallSite {
    file: &'static str,
    line: u32,
}

impl CallSite {
    pub(super) fn from_parts(file: &'static str, line: u32) -> Self {
        Self { file, line }
    }

    #[track_caller]
    pub(super) fn caller() -> Self {
        let location = std::panic::Location::caller();
        Self::from_parts(location.file(), location.line())
    }

    pub(super) fn is_in(self, file: &str) -> bool {
        self.file == file
    }

    // reuse-ignore: renders a file_name:line call site; DiagEvent::render formats event fields
    pub(super) fn render(self) -> String {
        let name = self
            .file
            .rsplit(['/', '\\'])
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(self.file);
        format!("{name}:{}", self.line)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WatchLine {
    pub(super) warn: bool,
    pub(super) text: String,
}

struct SiteState {
    last_logged: Option<Instant>,
    suppressed: u64,
}

pub(super) struct WriterWatch {
    hold_log_ms: AtomicU64,
    hold_warn_ms: u64,
    rate_limit_ms: u64,
    sites: Mutex<HashMap<String, SiteState>>,
}

impl WriterWatch {
    pub(super) fn new(hold_log: Duration, hold_warn: Duration, rate_limit: Duration) -> Self {
        Self {
            hold_log_ms: AtomicU64::new(hold_log.as_millis() as u64),
            hold_warn_ms: hold_warn.as_millis() as u64,
            rate_limit_ms: rate_limit.as_millis() as u64,
            sites: Mutex::new(HashMap::new()),
        }
    }

    pub(super) fn set_hold_log(&self, hold_log: Duration) {
        self.hold_log_ms
            .store(hold_log.as_millis() as u64, Ordering::Relaxed);
    }

    pub(super) fn observe(
        &self,
        lane: StoreLane,
        site: CallSite,
        held: Duration,
        wait: Duration,
        now: Instant,
    ) -> Option<WatchLine> {
        let threshold = Duration::from_millis(self.hold_log_ms.load(Ordering::Relaxed));
        if held < threshold {
            return None;
        }
        let key = site.render();
        let suppressed = {
            let mut sites = self.sites.lock().unwrap_or_else(|error| error.into_inner());
            let state = sites.entry(key.clone()).or_insert(SiteState {
                last_logged: None,
                suppressed: 0,
            });
            if let Some(last) = state.last_logged
                && now.saturating_duration_since(last) < Duration::from_millis(self.rate_limit_ms)
            {
                state.suppressed = state.suppressed.saturating_add(1);
                return None;
            }
            let suppressed = state.suppressed;
            state.suppressed = 0;
            state.last_logged = Some(now);
            suppressed
        };
        let warn = held >= Duration::from_millis(self.hold_warn_ms);
        let level = if warn { "warn" } else { "debug" };
        Some(WatchLine {
            warn,
            text: format!(
                "level={level} lane={lane:?} site={key} held_ms={} wait_ms={} suppressed={suppressed}",
                held.as_millis(),
                wait.as_millis(),
            ),
        })
    }
}

pub(super) fn record_job(
    watch: &WriterWatch,
    lane: StoreLane,
    site: CallSite,
    enqueued_at: Instant,
    started: Instant,
    finished: Instant,
) {
    let held = finished.saturating_duration_since(started);
    let wait = started.saturating_duration_since(enqueued_at);
    if let Some(line) = watch.observe(lane, site, held, wait, finished) {
        RING.record(line.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{SqliteTransferStore, StoreLane, monotonic_now};
    use std::sync::Mutex;
    use std::time::Duration;

    static RING_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn qr_d1_long_job_is_recorded_with_lane_and_site() {
        let watch = WriterWatch::new(
            Duration::from_millis(50),
            Duration::from_millis(250),
            Duration::from_secs(10),
        );
        let line = watch
            .observe(
                StoreLane::WriteBackground,
                CallSite::from_parts("crates/storage-sqlite/src/store/mod.rs", 42),
                Duration::from_millis(300),
                Duration::from_millis(7),
                monotonic_now(),
            )
            .expect("a 300 ms job is recorded");
        assert!(line.warn, ">= 250 ms must be WARN: {}", line.text);
        assert!(line.text.contains("level=warn"), "{}", line.text);
        assert!(line.text.contains("lane=WriteBackground"), "{}", line.text);
        assert!(line.text.contains("site=mod.rs:42"), "{}", line.text);
        assert!(line.text.contains("held_ms=300"), "{}", line.text);
        assert!(line.text.contains("wait_ms=7"), "{}", line.text);

        let _guard = RING_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteTransferStore::open(&dir.path().join("writer-watch.sqlite3")).unwrap();
        store.set_writer_hold_log_for_test(Duration::ZERO);
        let _ = crate::drain_writer_watch();

        let expected_foreground = CallSite::from_parts(file!(), line!() + 1).render();
        store.call(|_| Ok(())).unwrap();
        let expected_background = CallSite::from_parts(file!(), line!() + 1).render();
        store.call_background(|_| Ok(())).unwrap();
        let expected_search = CallSite::from_parts(file!(), line!() + 1).render();
        store.call_search(|_| Ok(())).unwrap();
        let expected_search_background = CallSite::from_parts(file!(), line!() + 1).render();
        store.call_search_background(|_| Ok(())).unwrap();
        store.call(|_| Ok(())).unwrap();

        let lines = crate::drain_writer_watch();
        for (expected, lane) in [
            (&expected_foreground, "WriteForeground"),
            (&expected_background, "WriteBackground"),
            (&expected_search, "WriteForeground"),
            (&expected_search_background, "WriteBackground"),
        ] {
            assert!(
                lines
                    .iter()
                    .any(|line| line.contains(&format!("site={expected}"))
                        && line.contains(&format!("lane={lane}"))),
                "missing site={expected} lane={lane}: {lines:?}"
            );
        }
    }

    #[test]
    fn qr_d5_read_job_is_recorded_with_its_call_site() {
        let _guard = RING_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteTransferStore::open(&dir.path().join("read-watch.sqlite3")).unwrap();
        store.set_writer_hold_log_for_test(Duration::ZERO);
        let _ = crate::drain_writer_watch();

        let expected = CallSite::from_parts(file!(), line!() + 1).render();
        store.call_read(|_| Ok(())).unwrap();

        let lines = crate::drain_writer_watch();
        assert!(
            lines.iter().any(
                |line| line.contains(&format!("site={expected}")) && line.contains("lane=Read")
            ),
            "missing site={expected} lane=Read: {lines:?}"
        );
    }

    #[test]
    fn qr_d1_short_job_is_silent() {
        let watch = WriterWatch::new(
            Duration::from_millis(50),
            Duration::from_millis(250),
            Duration::from_secs(10),
        );
        let line = watch.observe(
            StoreLane::WriteForeground,
            CallSite::from_parts("mod.rs", 10),
            Duration::from_millis(49),
            Duration::from_millis(5),
            monotonic_now(),
        );
        assert!(line.is_none(), "49 ms is below the 50 ms threshold");
    }

    #[test]
    fn qr_d1_rate_limit_counts_suppressed() {
        let watch = WriterWatch::new(
            Duration::from_millis(50),
            Duration::from_millis(250),
            Duration::from_secs(10),
        );
        let t0 = monotonic_now();
        let site = CallSite::from_parts("store/mod.rs", 90);
        let other = CallSite::from_parts("store/mod.rs", 91);
        let first = watch
            .observe(
                StoreLane::WriteForeground,
                site,
                Duration::from_millis(60),
                Duration::from_millis(5),
                t0,
            )
            .expect("first slow job recorded");
        assert!(!first.warn, "60 ms is DEBUG, not WARN: {}", first.text);
        assert!(first.text.contains("level=debug"), "{}", first.text);
        assert!(first.text.contains("suppressed=0"), "{}", first.text);

        for second in 1..=3 {
            let suppressed = watch.observe(
                StoreLane::WriteForeground,
                site,
                Duration::from_millis(60),
                Duration::from_millis(5),
                t0 + Duration::from_secs(second),
            );
            assert!(suppressed.is_none(), "one line per site per 10 s");
        }
        let other_line = watch
            .observe(
                StoreLane::WriteForeground,
                other,
                Duration::from_millis(60),
                Duration::from_millis(5),
                t0 + Duration::from_secs(2),
            )
            .expect("the rate limit is per call site");
        assert!(
            other_line.text.contains("suppressed=0"),
            "{}",
            other_line.text
        );

        let second = watch
            .observe(
                StoreLane::WriteForeground,
                site,
                Duration::from_millis(60),
                Duration::from_millis(5),
                t0 + Duration::from_secs(10),
            )
            .expect("after 10 s the site logs again");
        assert!(second.text.contains("suppressed=3"), "{}", second.text);
        let third = watch.observe(
            StoreLane::WriteForeground,
            site,
            Duration::from_millis(60),
            Duration::from_millis(5),
            t0 + Duration::from_secs(11),
        );
        assert!(third.is_none(), "suppressed count resets after a line");
    }

    #[test]
    fn qr_d1_site_has_no_path() {
        let backslash = CallSite::from_parts(
            r"X:\build\person\crates\storage-sqlite\src\store\mod.rs",
            120,
        )
        .render();
        assert_eq!(backslash, "mod.rs:120");
        let slash = CallSite::from_parts("/build/person/crates/storage-sqlite/src/store/mod.rs", 7)
            .render();
        assert_eq!(slash, "mod.rs:7");
        for site in [&backslash, &slash] {
            assert!(!site.contains('/'), "{site}");
            assert!(!site.contains('\\'), "{site}");
            assert!(!site.contains("person"), "{site}");
            assert!(!site.contains("crates"), "{site}");
        }
        let local = CallSite::caller().render();
        assert!(local.starts_with("writer_watch.rs:"), "{local}");
        assert!(!local.contains('/') && !local.contains('\\'), "{local}");
    }
}

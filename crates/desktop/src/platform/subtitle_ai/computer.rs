//! Adapter for `mypikpak_core::playback::subtitle_ai::ports::Computer` (SAI-R9).
//! Video memory is always served from memory and refreshed in the background at
//! most every `SAI_VRAM_REFRESH_INTERVAL` while callers keep asking.

use super::graphics::{self, VideoMemory};
use crate::{
    limits::{SAI_VRAM_BOTH_ENGINES_BYTES, SAI_VRAM_REFRESH_INTERVAL},
    platform::{clock, power},
};
use mypikpak_core::{playback::subtitle_ai::ports::Computer, tasks::TaskScope};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

type MemoryReader = Arc<dyn Fn() -> Option<VideoMemory> + Send + Sync>;
type BatteryReader = Arc<dyn Fn() -> Option<u8> + Send + Sync>;
type ClockReader = Arc<dyn Fn() -> Instant + Send + Sync>;
type JobSpawner = Arc<dyn Fn(Box<dyn FnOnce() + Send>) -> bool + Send + Sync>;

#[derive(Default)]
struct VramCache {
    memory: Option<VideoMemory>,
    last_refresh_started: Option<Instant>,
    refreshing: bool,
}

/// Real `Computer` adapter backed by NVML (cached) and `platform::power`.
pub struct SystemComputer {
    vram: Arc<Mutex<VramCache>>,
    read_memory: MemoryReader,
    read_battery: BatteryReader,
    now: ClockReader,
    spawn: JobSpawner,
    refresh_interval: Duration,
    required_bytes: u64,
}

impl SystemComputer {
    pub fn new() -> Self {
        Self::with_deps(
            Arc::new(graphics::nvidia_memory),
            Arc::new(power::battery_percent),
            Arc::new(clock::monotonic_now),
            Arc::new(|job| {
                crate::wiring::registry()
                    .spawn_os_thread("sai-vram-probe", TaskScope::Global, job)
                    .is_ok()
            }),
            SAI_VRAM_REFRESH_INTERVAL,
            SAI_VRAM_BOTH_ENGINES_BYTES,
        )
    }

    pub fn with_deps(
        read_memory: MemoryReader,
        read_battery: BatteryReader,
        now: ClockReader,
        spawn: JobSpawner,
        refresh_interval: Duration,
        required_bytes: u64,
    ) -> Self {
        Self {
            vram: Arc::new(Mutex::new(VramCache::default())),
            read_memory,
            read_battery,
            now,
            spawn,
            refresh_interval,
            required_bytes,
        }
    }

    fn maybe_refresh_vram(&self) {
        let now = (self.now)();
        let should_refresh = {
            let mut state = mypikpak_core::sync::lock(&self.vram);
            let due = state.last_refresh_started.is_none_or(|started| {
                now.saturating_duration_since(started) >= self.refresh_interval
            });
            if !state.refreshing && due {
                state.refreshing = true;
                state.last_refresh_started = Some(now);
                true
            } else {
                false
            }
        };
        if !should_refresh {
            return;
        }
        let cache = self.vram.clone();
        let read_memory = self.read_memory.clone();
        let spawned = (self.spawn)(Box::new(move || {
            struct ClearRefreshing(Arc<Mutex<VramCache>>);
            impl Drop for ClearRefreshing {
                fn drop(&mut self) {
                    mypikpak_core::sync::lock(&self.0).refreshing = false;
                }
            }
            let _clear = ClearRefreshing(cache.clone());
            let memory = read_memory();
            mypikpak_core::sync::lock(&cache).memory = memory;
        }));
        if !spawned {
            mypikpak_core::sync::lock(&self.vram).refreshing = false;
        }
    }
}

impl Default for SystemComputer {
    fn default() -> Self {
        Self::new()
    }
}

impl Computer for SystemComputer {
    fn engines_fit_together(&self) -> bool {
        let cached = mypikpak_core::sync::lock(&self.vram).memory;
        self.maybe_refresh_vram();
        graphics::engines_fit(cached, self.required_bytes)
    }

    fn battery_percent(&self) -> Option<u8> {
        (self.read_battery)()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::VecDeque,
        sync::atomic::{AtomicUsize, Ordering},
    };

    type JobQueue = Arc<Mutex<VecDeque<Box<dyn FnOnce() + Send>>>>;

    struct FakeClock {
        origin: Instant,
        elapsed: Mutex<Duration>,
    }

    impl FakeClock {
        fn new() -> Self {
            Self {
                origin: clock::monotonic_now(),
                elapsed: Mutex::new(Duration::ZERO),
            }
        }

        fn now(&self) -> Instant {
            self.origin + *mypikpak_core::sync::lock(&self.elapsed)
        }

        fn advance(&self, by: Duration) {
            *mypikpak_core::sync::lock(&self.elapsed) += by;
        }
    }

    fn run_next(queue: &JobQueue) -> bool {
        let job = mypikpak_core::sync::lock(queue).pop_front();
        match job {
            Some(job) => {
                job();
                true
            }
            None => false,
        }
    }

    fn queued_spawner(queue: &JobQueue) -> JobSpawner {
        let queue = queue.clone();
        Arc::new(move |job| {
            mypikpak_core::sync::lock(&queue).push_back(job);
            true
        })
    }

    fn memory_with_free(free_bytes: u64) -> VideoMemory {
        VideoMemory {
            total_bytes: free_bytes,
            free_bytes,
            used_bytes: 0,
        }
    }

    #[test]
    fn sai_r9_both_engines_stay_only_with_enough_video_memory() {
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let clock = Arc::new(FakeClock::new());
        let reading = Arc::new(Mutex::new(Some(memory_with_free(
            SAI_VRAM_BOTH_ENGINES_BYTES - 1,
        ))));
        let reading_reader = reading.clone();
        let clock_reader = clock.clone();

        let computer = SystemComputer::with_deps(
            Arc::new(move || *mypikpak_core::sync::lock(&reading_reader)),
            Arc::new(|| None),
            Arc::new(move || clock_reader.now()),
            queued_spawner(&queue),
            SAI_VRAM_REFRESH_INTERVAL,
            SAI_VRAM_BOTH_ENGINES_BYTES,
        );

        // First call never blocks and sees unknown memory.
        assert!(!computer.engines_fit_together());
        assert!(run_next(&queue));
        // 1 byte below the limit -> false.
        assert!(!computer.engines_fit_together());
        assert!(!run_next(&queue));

        // Exactly at the limit after the refresh interval -> true.
        *mypikpak_core::sync::lock(&reading) = Some(memory_with_free(SAI_VRAM_BOTH_ENGINES_BYTES));
        clock.advance(SAI_VRAM_REFRESH_INTERVAL);
        assert!(!computer.engines_fit_together());
        assert!(run_next(&queue));
        assert!(computer.engines_fit_together());
    }

    #[test]
    fn sai_r9_an_unknown_card_runs_one_engine_at_a_time() {
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let clock = Arc::new(FakeClock::new());
        let clock_reader = clock.clone();

        let computer = SystemComputer::with_deps(
            Arc::new(|| None),
            Arc::new(|| None),
            Arc::new(move || clock_reader.now()),
            queued_spawner(&queue),
            SAI_VRAM_REFRESH_INTERVAL,
            SAI_VRAM_BOTH_ENGINES_BYTES,
        );

        assert!(!computer.engines_fit_together());
        assert!(run_next(&queue));
        assert!(!computer.engines_fit_together());
        assert!(!graphics::engines_fit(None, SAI_VRAM_BOTH_ENGINES_BYTES));
    }

    #[test]
    fn sai_r9_on_mains_the_battery_does_not_count() {
        assert_eq!(power::battery_percent_of(1, 0, 15), None);
        assert_eq!(power::battery_percent_of(1, 4, 10), None);
        assert_eq!(power::battery_percent_of(0, 0x80, 15), None);
        assert_eq!(power::battery_percent_of(0, 0xff, 15), None);
        assert_eq!(power::battery_percent_of(255, 0, 15), None);
        assert_eq!(power::battery_percent_of(0, 0, 255), None);
        assert_eq!(power::battery_percent_of(0, 0, 25), Some(25));

        let computer = SystemComputer::with_deps(
            Arc::new(|| None),
            Arc::new(|| power::battery_percent_of(1, 0, 12)),
            Arc::new(clock::monotonic_now),
            Arc::new(|_| false),
            SAI_VRAM_REFRESH_INTERVAL,
            SAI_VRAM_BOTH_ENGINES_BYTES,
        );
        assert_eq!(computer.battery_percent(), None);
    }

    #[test]
    fn sai_r9_vram_refreshes_in_background_at_most_every_30_seconds() {
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let clock = Arc::new(FakeClock::new());
        let reads = Arc::new(AtomicUsize::new(0));
        let reads_reader = reads.clone();
        let clock_reader = clock.clone();

        let computer = SystemComputer::with_deps(
            Arc::new(move || {
                reads_reader.fetch_add(1, Ordering::Relaxed);
                Some(memory_with_free(SAI_VRAM_BOTH_ENGINES_BYTES))
            }),
            Arc::new(|| None),
            Arc::new(move || clock_reader.now()),
            queued_spawner(&queue),
            SAI_VRAM_REFRESH_INTERVAL,
            SAI_VRAM_BOTH_ENGINES_BYTES,
        );

        assert!(!computer.engines_fit_together());
        assert_eq!(reads.load(Ordering::Relaxed), 0);
        assert!(run_next(&queue));
        assert_eq!(reads.load(Ordering::Relaxed), 1);
        assert!(computer.engines_fit_together());

        clock.advance(Duration::from_secs(29));
        assert!(computer.engines_fit_together());
        assert!(!run_next(&queue));
        assert_eq!(reads.load(Ordering::Relaxed), 1);

        clock.advance(Duration::from_secs(1));
        assert!(computer.engines_fit_together());
        assert!(run_next(&queue));
        assert_eq!(reads.load(Ordering::Relaxed), 2);
    }
}

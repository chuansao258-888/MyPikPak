use std::time::Duration;

use mypikpak_core::{
    cloud::ports::{CloudClock, CloudFuture},
    transfers::ports::{Clock, TransferFuture},
};

/// Monotonic millisecond clock; the origin is arbitrary and never wall time.
pub struct MonotonicClock {
    #[cfg(windows)]
    origin: i64,
    #[cfg(windows)]
    frequency: i64,
    #[cfg(not(windows))]
    origin: std::time::Instant,
}

impl MonotonicClock {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Performance::{
                QueryPerformanceCounter, QueryPerformanceFrequency,
            };
            let mut frequency = 0i64;
            let mut origin = 0i64;
            // QPC is documented to never fail on Windows XP or later.
            unsafe {
                QueryPerformanceFrequency(&mut frequency);
                QueryPerformanceCounter(&mut origin);
            }
            Self { origin, frequency }
        }
        #[cfg(not(windows))]
        {
            Self {
                origin: std::time::Instant::now(),
            }
        }
    }
}

impl Default for MonotonicClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for MonotonicClock {
    fn unix_ms(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }

    fn now_ms(&self) -> u64 {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Performance::QueryPerformanceCounter;
            let mut counter = 0i64;
            unsafe { QueryPerformanceCounter(&mut counter) };
            let elapsed = counter.saturating_sub(self.origin);
            (elapsed.saturating_mul(1000) / self.frequency.max(1)) as u64
        }
        #[cfg(not(windows))]
        {
            self.origin.elapsed().as_millis() as u64
        }
    }

    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> TransferFuture<'a, ()> {
        let wait = deadline_ms.saturating_sub(<Self as Clock>::now_ms(self));
        Box::pin(async move {
            if wait > 0 {
                tokio::time::sleep(Duration::from_millis(wait)).await;
            }
            Ok(())
        })
    }
}

impl CloudClock for MonotonicClock {
    fn now_ms(&self) -> u64 {
        <Self as Clock>::now_ms(self)
    }

    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> CloudFuture<'a, ()> {
        let wait = deadline_ms.saturating_sub(<Self as Clock>::now_ms(self));
        Box::pin(async move {
            if wait > 0 {
                tokio::time::sleep(Duration::from_millis(wait)).await;
            }
            Ok(())
        })
    }
}

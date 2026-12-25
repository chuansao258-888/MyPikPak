use std::time::{Duration, SystemTime};

use mypikpak_core::{
    cloud::ports::{CloudClock, CloudFuture},
    share::ShareClock,
    transfers::ports::{Clock, TransferFuture},
};
use mypikpak_domain::time::CalendarDate;

/// Wall-clock read entry point (BE-R7): every platform module reads the wall
/// clock through here so the ban surface stays one file.
#[allow(clippy::disallowed_methods, reason = "BE-R7 entry point")]
pub(crate) fn now_utc() -> SystemTime {
    SystemTime::now()
}

/// Monotonic timestamp entry point (BE-R7): the single desktop call to
/// `Instant::now`.
#[allow(clippy::disallowed_methods, reason = "BE-R7 entry point")]
pub(crate) fn monotonic_now() -> std::time::Instant {
    std::time::Instant::now()
}

/// Opaque in-memory token tag from process-randomised hashing (BE-R7).
pub(crate) fn random_hash_tag(parts: &[&[u8]], salt: u8) -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};

    let mut hasher = RandomState::new().build_hasher();
    for part in parts {
        hasher.write(part);
    }
    hasher.write_u8(salt);
    format!("{:016x}", hasher.finish())
}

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
                origin: monotonic_now(),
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
    #[allow(clippy::disallowed_methods, reason = "BE-R7 entry point")]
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
                mypikpak_core::retry::sleep_for(Duration::from_millis(wait)).await;
            }
            Ok(())
        })
    }
}

impl ShareClock for MonotonicClock {
    fn today_local(&self) -> CalendarDate {
        local_calendar_date_now()
    }
}

impl mypikpak_core::library::ports::ScrapeClock for MonotonicClock {
    fn now_ms(&self) -> u64 {
        // F-13: the JavDB door's 1 h deadline follows monotonic time, so a
        // wall-clock correction can neither extend nor shorten it.
        <Self as Clock>::now_ms(self)
    }
}

#[allow(clippy::disallowed_methods, reason = "BE-R7 entry point")]
fn local_calendar_date_now() -> CalendarDate {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::SYSTEMTIME;
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;

        let mut st = SYSTEMTIME {
            wYear: 0,
            wMonth: 0,
            wDayOfWeek: 0,
            wDay: 0,
            wHour: 0,
            wMinute: 0,
            wSecond: 0,
            wMilliseconds: 0,
        };
        // SAFETY: `st` is a valid writable `SYSTEMTIME` struct; `GetLocalTime` writes the current local date and time to it.
        unsafe { GetLocalTime(&mut st) };
        CalendarDate::new(i32::from(st.wYear), st.wMonth as u8, st.wDay as u8)
    }
    #[cfg(not(windows))]
    {
        // Desktop targets Windows; non-Windows builds fall back to UTC.
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        CalendarDate::from_local_unix_seconds(secs, 0)
    }
}

impl CloudClock for MonotonicClock {
    fn now_ms(&self) -> u64 {
        <Self as Clock>::now_ms(self)
    }

    fn unix_ms(&self) -> u64 {
        <Self as Clock>::unix_ms(self)
    }

    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> CloudFuture<'a, ()> {
        let wait = deadline_ms.saturating_sub(<Self as Clock>::now_ms(self));
        Box::pin(async move {
            if wait > 0 {
                mypikpak_core::retry::sleep_for(Duration::from_millis(wait)).await;
            }
            Ok(())
        })
    }
}

/// Platform local UTC offset resolver for custom share expiration dates.
pub struct SystemLocalOffset;

impl SystemLocalOffset {
    pub fn offset_secs(&self, date: CalendarDate) -> i32 {
        local_offset_secs_for(date)
    }
}

fn local_offset_secs_for(date: CalendarDate) -> i32 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::{
            GetTimeZoneInformationForYear, SystemTimeToFileTime, TIME_ZONE_INFORMATION,
            TzSpecificLocalTimeToSystemTime,
        };

        let Ok(year) = u16::try_from(date.year) else {
            return 0;
        };
        if !(1601..=30827).contains(&year) {
            return 0;
        }
        let local_st = SYSTEMTIME {
            wYear: year,
            wMonth: u16::from(date.month),
            wDayOfWeek: 0,
            wDay: u16::from(date.day),
            wHour: 23,
            wMinute: 59,
            wSecond: 59,
            wMilliseconds: 0,
        };
        // SAFETY: `TIME_ZONE_INFORMATION` is a C POD struct; zero-init is valid before out-param write.
        let mut tzi: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: `ptzi` points to valid writable `TIME_ZONE_INFORMATION`; `pdtzi` is null per Win32 docs.
        let has_tzi =
            unsafe { GetTimeZoneInformationForYear(year, std::ptr::null(), &mut tzi) } != 0;
        let tzi_ptr = if has_tzi { &tzi } else { std::ptr::null() };

        let mut utc_st = SYSTEMTIME {
            wYear: 0,
            wMonth: 0,
            wDayOfWeek: 0,
            wDay: 0,
            wHour: 0,
            wMinute: 0,
            wSecond: 0,
            wMilliseconds: 0,
        };
        // SAFETY: `local_st` and `utc_st` are valid `SYSTEMTIME` values; `tzi_ptr` is null or initialized.
        if unsafe { TzSpecificLocalTimeToSystemTime(tzi_ptr, &local_st, &mut utc_st) } == 0 {
            return 0;
        }

        let mut local_ft = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut utc_ft = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        // SAFETY: Pointers reference valid initialized `SYSTEMTIME` and writable `FILETIME` structs.
        let converted = unsafe {
            SystemTimeToFileTime(&local_st, &mut local_ft) != 0
                && SystemTimeToFileTime(&utc_st, &mut utc_ft) != 0
        };
        if !converted {
            return 0;
        }
        let filetime_ticks =
            |ft: FILETIME| ((ft.dwHighDateTime as i64) << 32) | (ft.dwLowDateTime as i64);
        ((filetime_ticks(local_ft) - filetime_ticks(utc_ft)) / 10_000_000) as i32
    }
    #[cfg(not(windows))]
    {
        // Desktop targets Windows; non-Windows builds fall back to UTC (0).
        let _ = date;
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_local_offset_is_within_valid_timezone_bounds() {
        let offset = SystemLocalOffset.offset_secs(CalendarDate::new(2026, 12, 1));
        assert!(
            (-14 * 3_600..=14 * 3_600).contains(&offset),
            "offset {offset} out of +-14h range"
        );
        assert_eq!(offset % 900, 0, "offset {offset} must be a 15-min multiple");
    }

    #[test]
    fn scrape_clock_is_monotonic_and_not_wall_time() {
        use mypikpak_core::library::ports::ScrapeClock;
        let clock = MonotonicClock::new();
        let scrape = ScrapeClock::now_ms(&clock);
        let transfer = <MonotonicClock as Clock>::now_ms(&clock);
        assert!(
            scrape < 365 * 24 * 60 * 60 * 1000,
            "the JavDB door must use the monotonic source, not wall time: {scrape}"
        );
        assert!(
            scrape <= transfer,
            "monotonic scrape clock {scrape} is behind the transfer clock {transfer}"
        );
    }
}

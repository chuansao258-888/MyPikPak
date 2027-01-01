//! Sizes (`2GB`, 1024 based) and dates (`2026-01-01`, start of that day here).

use std::ptr::null;

use mypikpak_domain::time::CalendarDate;
use windows_sys::Win32::{Foundation::SYSTEMTIME, System::Time::TzSpecificLocalTimeToSystemTime};

use super::{see, usage};
use crate::args::commands::Spec;
use mypikpak_domain::{control::ControlError, limits::CONTROL_SIZE_STEP as SIZE_STEP};

pub(super) fn size_bytes(flag: &str, typed: &str, spec: &Spec) -> Result<u64, ControlError> {
    let typed = typed.trim();
    let split = typed
        .find(|sign: char| !sign.is_ascii_digit())
        .unwrap_or(typed.len());
    let (number, unit) = typed.split_at(split);
    let amount: u64 = number.parse().map_err(|_| bad_size(flag, typed, spec))?;
    let unit = unit.trim().to_ascii_uppercase();
    let step = match unit.as_str() {
        "" | "B" => 1,
        "K" | "KB" => SIZE_STEP,
        "M" | "MB" => SIZE_STEP.saturating_pow(2),
        "G" | "GB" => SIZE_STEP.saturating_pow(3),
        "T" | "TB" => SIZE_STEP.saturating_pow(4),
        _ => return Err(bad_size(flag, typed, spec)),
    };
    amount
        .checked_mul(step)
        .ok_or_else(|| bad_size(flag, typed, spec))
}

fn bad_size(flag: &str, typed: &str, spec: &Spec) -> ControlError {
    usage(
        format!("{flag} needs a size as 2GB or 500MB, not {typed}."),
        see(spec),
    )
}

/// Start of that local day, as UTC RFC 3339.
// reuse-ignore: converts local calendar date to UTC RFC 3339; parse_rfc3339_utc_ms parses RFC 3339 to ms
pub(super) fn day_start_utc(flag: &str, typed: &str, spec: &Spec) -> Result<String, ControlError> {
    let date = parse_day(typed).ok_or_else(|| {
        usage(
            format!("{flag} needs a date as 2026-01-01, not {typed}."),
            see(spec),
        )
    })?;
    let local = SYSTEMTIME {
        wYear: date.year as u16,
        wMonth: u16::from(date.month),
        wDayOfWeek: 0,
        wDay: u16::from(date.day),
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    // SAFETY: a zeroed SYSTEMTIME is a valid out value.
    let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers name SYSTEMTIME values that live for the call.
    let converted = unsafe { TzSpecificLocalTimeToSystemTime(null(), &local, &mut utc) };
    if converted == 0 {
        return Err(usage(
            format!("{flag} could not read the start of {typed} here."),
            see(spec),
        ));
    }
    Ok(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        utc.wYear, utc.wMonth, utc.wDay, utc.wHour, utc.wMinute, utc.wSecond
    ))
}

pub(super) fn parse_day(typed: &str) -> Option<CalendarDate> {
    let bytes = typed.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year = typed.get(0..4)?.parse().ok()?;
    let month = typed.get(5..7)?.parse().ok()?;
    let day = typed.get(8..10)?.parse().ok()?;
    let date = CalendarDate::new(year, month, day);
    date.is_valid().then_some(date)
}

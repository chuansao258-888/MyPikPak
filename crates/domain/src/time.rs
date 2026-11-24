//! Single RFC 3339 parse/format implementation for the whole workspace
//! (IR-04): core search indexing and desktop DTO projection share these
//! functions; no second implementation is allowed (L-06).

/// RFC 3339 `YYYY-MM-DDTHH:MM:SS(.frac)?(+HH:MM|-HH:MM|Z)` to epoch
/// milliseconds. Unparseable values index as oldest instead of guessing.
pub fn parse_rfc3339_utc_ms(value: Option<&str>) -> Option<i64> {
    let value = value?.trim();
    let split_at = value.char_indices().find_map(|(index, character)| {
        (index >= 19 && matches!(character, '+' | '-' | 'Z')).then_some(index)
    });
    let (datetime, offset) = match split_at {
        Some(at) => value.split_at(at),
        None => (value, "Z"),
    };
    let bytes = datetime.as_bytes();
    if bytes.len() < 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || (bytes[10] != b'T' && bytes[10] != b' ')
    {
        return None;
    }
    let number = |range: std::ops::Range<usize>| {
        datetime
            .get(range)
            .and_then(|part| part.parse::<i64>().ok())
    };
    let (Some(year), Some(month), Some(day)) = (number(0..4), number(5..7), number(8..10)) else {
        return None;
    };
    let (Some(hour), Some(minute), Some(second)) = (number(11..13), number(14..16), number(17..19))
    else {
        return None;
    };
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let fraction_ms = match datetime.get(19..) {
        Some("") => 0,
        Some(fraction)
            if fraction.starts_with('.')
                && fraction[1..].bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            let digits = &fraction[1..];
            let mut milliseconds = 0i64;
            for byte in digits.bytes().take(3) {
                milliseconds = milliseconds * 10 + i64::from(byte - b'0');
            }
            for _ in digits.len().min(3)..3 {
                milliseconds *= 10;
            }
            milliseconds
        }
        _ => return None,
    };
    let offset_seconds = if offset == "Z" || offset.is_empty() {
        0
    } else if offset.len() == 6 && offset.as_bytes()[3] == b':' && offset.as_bytes()[0] != b'Z' {
        let sign = if offset.as_bytes()[0] == b'+' { 1 } else { -1 };
        let (Ok(hours), Ok(minutes)) = (offset[1..3].parse::<i64>(), offset[4..6].parse::<i64>())
        else {
            return None;
        };
        sign * (hours * 3_600 + minutes * 60)
    } else {
        return None;
    };
    let days = days_from_civil(year, month, day);
    (days * 86_400 + hour * 3_600 + minute * 60 + second - offset_seconds)
        .checked_mul(1_000)?
        .checked_add(fraction_ms)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_adj = month + if month <= 2 { 9 } else { -3 };
    let day_of_year = (153 * month_adj + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_adj = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_adj + 2) / 5 + 1;
    let month = month_adj + if month_adj < 10 { 3 } else { -9 };
    (year + i64::from(month <= 2), month, day)
}

/// Epoch milliseconds to a UTC `YYYY-MM-DDTHH:MM:SS.mmmZ` stamp.
pub fn format_rfc3339_utc_ms(value: i64) -> String {
    let seconds = value.div_euclid(1_000);
    let millis = value.rem_euclid(1_000);
    let days = seconds.div_euclid(86_400);
    let time = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        time / 3_600,
        (time % 3_600) / 60,
        time % 60
    )
}

#[cfg(test)]
mod tests {
    use super::{format_rfc3339_utc_ms, parse_rfc3339_utc_ms};

    #[test]
    fn rfc3339_offsets_fraction_and_invalid_values_are_parsed_exactly() {
        assert_eq!(
            parse_rfc3339_utc_ms(Some("1970-01-01T10:00:00+08:00")),
            Some(7_200_000)
        );
        assert_eq!(
            parse_rfc3339_utc_ms(Some("1970-01-01T10:00:00.123-05:00")),
            Some(54_000_123)
        );
        assert_eq!(
            parse_rfc3339_utc_ms(Some("1970-01-01T10:00:00Z")),
            Some(36_000_000)
        );
        assert_eq!(
            parse_rfc3339_utc_ms(Some("1970-01-01T10:00:00")),
            Some(36_000_000)
        );
        assert_eq!(parse_rfc3339_utc_ms(Some("not-a-time")), None);
    }

    #[test]
    fn rfc3339_formatting_round_trips_parse_at_millisecond_precision() {
        for ms in [0_i64, 36_000_000, 54_000_123, -1_000, 1_753_512_345_678] {
            assert_eq!(
                parse_rfc3339_utc_ms(Some(&format_rfc3339_utc_ms(ms))),
                Some(ms)
            );
        }
    }
}

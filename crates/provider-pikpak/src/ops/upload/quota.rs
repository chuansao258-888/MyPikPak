//! LUP-B21: the `ratelimit-*` headers of a create as quotas for the gate.
//!
//! A quota needs its limit, its rest and the time that is left. The time comes
//! from `ratelimit-reset*` or from the window in the value (`500;w=60`). A
//! header that only names its window (`ratelimit-quota-day-upload`) does not
//! tell when the day ends, and what it counts is not measured yet
//! (large-uploads.md section 6): it sets no distance.

use std::{collections::BTreeMap, sync::Mutex};

use mypikpak_core::{sync::lock, transfers::UploadQuota};

use super::stats::{is_remaining_quota_header, parse_leading_u64, validate_ratelimit_header};
use crate::transport::tuning::UPLOAD_QUOTA_RESET_MAX_SECS;

/// The quotas of the newest create, until the upload that sent it takes them.
static LAST: Mutex<Option<Vec<UploadQuota>>> = Mutex::new(None);

pub(crate) fn remember(headers: &[(&str, &str)]) {
    let quotas = parse(headers);
    if !quotas.is_empty() {
        *lock(&LAST) = Some(quotas);
    }
}

pub(crate) fn take() -> Option<Vec<UploadQuota>> {
    lock(&LAST).take()
}

#[derive(Default)]
struct Parts {
    limit: Option<u64>,
    rest: Option<u64>,
    reset_secs: Option<u64>,
    window_secs: Option<u64>,
}

fn parse(headers: &[(&str, &str)]) -> Vec<UploadQuota> {
    let mut groups: BTreeMap<String, Parts> = BTreeMap::new();
    for (name, value) in headers {
        let Some((name, value)) = validate_ratelimit_header(name, value) else {
            continue;
        };
        // `ratelimit-<role>[-<what>]`: the same <what> belongs together.
        let mut words = name.splitn(3, '-').skip(1);
        let (Some(role), what) = (words.next(), words.next().unwrap_or_default()) else {
            continue;
        };
        let parts = groups.entry(what.to_owned()).or_default();
        let number = parse_leading_u64(&value);
        match role {
            "quota" | "limit" => parts.limit = number,
            "reset" => {
                parts.reset_secs = number.filter(|secs| *secs <= UPLOAD_QUOTA_RESET_MAX_SECS);
            }
            _ if is_remaining_quota_header(role) => parts.rest = number,
            _ => {}
        }
        if let Some(secs) = window_secs(&value) {
            parts.window_secs = Some(secs);
        }
    }
    groups
        .into_values()
        .filter_map(|parts| {
            Some(UploadQuota {
                limit: parts.limit?,
                rest: parts.rest?,
                left_ms: parts
                    .reset_secs
                    .or(parts.window_secs)?
                    .saturating_mul(1_000),
            })
        })
        .collect()
}

/// The `w=60` of `500;w=60`.
fn window_secs(value: &str) -> Option<u64> {
    value
        .split([';', ','])
        .find_map(|part| part.trim().strip_prefix("w="))
        .and_then(parse_leading_u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lup_b21_a_quota_is_read_from_limit_rest_and_time() {
        assert_eq!(
            parse(&[
                ("RateLimit-Quota-Upload", "500;w=60"),
                ("RateLimit-Remaining-Upload", "490"),
            ]),
            [UploadQuota {
                limit: 500,
                rest: 490,
                left_ms: 60_000,
            }]
        );
        assert_eq!(
            parse(&[
                ("ratelimit-limit", "100, 100;w=60"),
                ("ratelimit-remaining", "40"),
                ("ratelimit-reset", "12"),
            ]),
            [UploadQuota {
                limit: 100,
                rest: 40,
                left_ms: 12_000,
            }]
        );
    }

    /// The names of a real create (LUP-B02) tell no time.
    #[test]
    fn lup_b21_recorded_day_headers_set_no_distance() {
        assert!(
            parse(&[
                ("ratelimit-quota-day-upload", "1000"),
                ("ratelimit-remaining-day-upload", "990"),
            ])
            .is_empty()
        );
        // A date is not a time to wait, and a rest without a limit is nothing.
        assert!(
            parse(&[
                ("ratelimit-limit", "100"),
                ("ratelimit-remaining", "40"),
                ("ratelimit-reset", "1798243200"),
            ])
            .is_empty()
        );
        assert!(parse(&[("ratelimit-remaining", "40"), ("ratelimit-reset", "5")]).is_empty());
    }
}

//! Pure retry policy and delay decisions (BE-R2).

use crate::http::HttpClass;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub initial_delay_ms: u64,
    pub max_delay_ms: u64,
    /// Backoff multiplier in tenths, e.g. `10` = 1x, `20` = 2x.
    pub multiplier_x10: u32,
    pub jitter: bool,
    pub honor_retry_after: bool,
}

/// Delay before the next attempt after `attempt` (zero-based) has failed.
/// `None` means the attempt budget is exhausted.
// reuse-ignore: the one RetryPolicy backoff function (BE-R2 entry); SUBTITLE_RETRY_POLICY is a policy constant consumed through it, not a duplicate
pub fn next_delay_ms(
    policy: &RetryPolicy,
    attempt: u32,
    retry_after_ms: Option<u64>,
) -> Option<u64> {
    if attempt.saturating_add(1) >= policy.max_attempts {
        return None;
    }
    let mut delay = policy.initial_delay_ms.min(policy.max_delay_ms);
    for _ in 0..attempt {
        let scaled = u128::from(delay) * u128::from(policy.multiplier_x10) / 10;
        let next = u64::try_from(scaled)
            .unwrap_or(u64::MAX)
            .min(policy.max_delay_ms);
        if next == delay {
            break;
        }
        delay = next;
    }
    if policy.jitter && delay > 0 {
        let spread = delay / 5;
        let mixed = u64::from(attempt).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        delay = delay
            .saturating_sub(spread)
            .saturating_add(mixed % (spread + 1))
            .min(policy.max_delay_ms);
    }
    if policy.honor_retry_after
        && let Some(retry_after) = retry_after_ms
    {
        delay = delay.max(retry_after);
    }
    Some(delay)
}

/// Whether the class may be retried automatically. `AmbiguousWrite` never is:
/// a write that may have applied is surfaced to the caller instead (ERR-03).
pub fn should_retry(class: &HttpClass, write: bool) -> bool {
    match class {
        HttpClass::Retryable { .. } => !write,
        HttpClass::RateLimited { .. } => true,
        HttpClass::AmbiguousWrite => false,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_delay_ms_caps_at_max_for_large_attempts_without_exhausting() {
        let policy = RetryPolicy {
            max_attempts: u32::MAX,
            initial_delay_ms: 50,
            max_delay_ms: 1_000,
            multiplier_x10: 20,
            jitter: false,
            honor_retry_after: false,
        };
        assert_eq!(next_delay_ms(&policy, 0, None), Some(50));
        assert_eq!(next_delay_ms(&policy, 5, None), Some(1_000));
        assert_eq!(next_delay_ms(&policy, u32::MAX - 2, None), Some(1_000));
        assert_eq!(next_delay_ms(&policy, u32::MAX - 1, None), None);
    }
}

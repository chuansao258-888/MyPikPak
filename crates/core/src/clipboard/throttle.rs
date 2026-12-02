/// CLIP-1: focus-triggered clipboard reads must be spaced by at least
/// `interval_ms`; the clock value is injected so callers stay testable.
#[derive(Debug)]
pub struct FocusThrottle {
    interval_ms: i64,
    last_ms: Option<i64>,
}

impl FocusThrottle {
    pub const fn new(interval_ms: i64) -> Self {
        Self {
            interval_ms,
            last_ms: None,
        }
    }

    pub fn allow(&mut self, now_ms: i64) -> bool {
        if self
            .last_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < self.interval_ms)
        {
            return false;
        }
        self.last_ms = Some(now_ms);
        true
    }
}

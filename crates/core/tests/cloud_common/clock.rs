use super::*;

impl CloudClock for TestClock {
    fn now_ms(&self) -> u64 {
        <TestClock as Clock>::now_ms(self)
    }

    fn unix_ms(&self) -> u64 {
        <TestClock as Clock>::unix_ms(self)
    }

    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> CloudFuture<'a, ()> {
        <TestClock as Clock>::sleep_until(self, deadline_ms)
    }
}

//! Shared HTTP client tuning (PERF-R1 addendum / PERF-F18 item 2).
//!
//! One `reqwest::Client` is built per plane (JSON API, content byte plane,
//! OSS data plane) at assembly time and reused by every request on that
//! plane, so connection pooling and TCP behavior belong
//! to one place. The tuning is a value, not a hidden builder mutation: the
//! tests below assert the configuration the planes are built with, and each
//! `new()` funnels its builder through [`apply`] so no plane can drift.

use std::time::Duration;

/// The load-bearing knobs every plane's client must carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientTuning {
    /// No latency-bounding Nagle waits on small API requests.
    pub tcp_nodelay: bool,
    /// Idle keep-alive connections the pool retains between requests.
    pub pool_idle_timeout: Duration,
    pub pool_max_idle_per_host: usize,
}

pub const fn client_tuning() -> ClientTuning {
    ClientTuning {
        tcp_nodelay: true,
        pool_idle_timeout: Duration::from_secs(90),
        pool_max_idle_per_host: 16,
    }
}

/// Apply the shared tuning to a plane's builder. Plane-specific timeouts
/// (connect / request) stay with the caller and are set before or after.
pub fn apply(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    let tuning = client_tuning();
    // HTTP/2 is deliberately not enabled: reqwest's `http2` feature would add
    // `h2` to the workspace (no new dependencies, PERF-R1 ruling 2026-11-27).
    builder
        .tcp_nodelay(tuning.tcp_nodelay)
        .pool_idle_timeout(tuning.pool_idle_timeout)
        .pool_max_idle_per_host(tuning.pool_max_idle_per_host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tuned_builder_carries_nodelay_and_pool_reuse() {
        let tuning = client_tuning();
        assert!(tuning.tcp_nodelay, "nodelay must stay on for API latency");
        assert!(
            tuning.pool_idle_timeout > Duration::ZERO
                && tuning.pool_idle_timeout < Duration::from_secs(600),
            "idle pool connections must be kept long enough to reuse, not forever"
        );
        assert!(
            tuning.pool_max_idle_per_host > 0,
            "the pooled client must reuse connections per host"
        );
    }

    #[test]
    fn apply_produces_a_buildable_client_for_every_plane() {
        // The clients are lazy: no socket is opened here.
        let json_plane = apply(reqwest::Client::builder().timeout(Duration::from_secs(20)));
        let content_plane =
            apply(reqwest::Client::builder().connect_timeout(Duration::from_secs(20)));
        let oss_plane = apply(reqwest::Client::builder().connect_timeout(Duration::from_secs(15)));
        assert!(json_plane.build().is_ok());
        assert!(content_plane.build().is_ok());
        assert!(oss_plane.build().is_ok());
    }
}

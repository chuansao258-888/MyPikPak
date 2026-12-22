//! Throwaway API-leg timing diagnostics (DIAG-2).
//!
//! A browse or batchGet thumbnail batch is slow exactly when the API leg is
//! slow (server time, 429/5xx back-off, captcha single-flight) and nothing in
//! the release log measures that leg. `Client::read_detailed` and the captcha
//! single-flight record one redacted line each into this ring; the desktop host
//! drains it into the rolling file log under the `api` target.
//!
//! SECURITY: only the HTTP method, the code-authored request path (never the
//! query), the final status and durations are stored. Tokens, headers, id lists
//! and URLs are dropped at the call site.
//!
//! Remove this module once the API leg is understood.

use mypikpak_core::bounded_ring::BoundedRing;

static RING: BoundedRing = BoundedRing::new(crate::transport::tuning::API_DIAG_CAP);

/// Records one redacted diagnostic line, keeping the newest `CAP` entries.
/// LIB-R1-3: a PikPak `error` code is server text; only a short code-shaped
/// token may reach the log (no newlines, no free text).
pub(crate) fn safe_server_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        .take(64)
        .collect()
}

pub fn record(line: String) {
    RING.record(line);
}

/// Takes and returns all buffered lines.
pub fn drain() -> Vec<String> {
    RING.drain()
}

#[cfg(test)]
mod diag2_tests {
    use super::*;
    use crate::ops::client::{Client, request};
    use crate::transport::{
        ApiRequest, ApiResponse, ApiTransport, SecretText, Sleeper, TokioSleeper, TransportFuture,
    };
    use serde_json::Value;
    use std::future::Future;

    /// Succeeds with `status` on every attempt.
    struct FixedStatus(u16);
    impl ApiTransport for FixedStatus {
        fn send<'a>(&'a self, _request: ApiRequest) -> TransportFuture<'a> {
            Box::pin(async move {
                Ok(ApiResponse {
                    status: self.0,
                    body: Value::Null,
                })
            })
        }
    }

    /// Answers every attempt with the same status and JSON body.
    struct FixedReply(u16, Value);
    impl ApiTransport for FixedReply {
        fn send<'a>(&'a self, _request: ApiRequest) -> TransportFuture<'a> {
            Box::pin(async move {
                Ok(ApiResponse {
                    status: self.0,
                    body: self.1.clone(),
                })
            })
        }
    }

    /// 429 on the first attempt, 200 afterwards.
    #[derive(Default)]
    struct ThrottledOnce {
        sends: std::sync::atomic::AtomicUsize,
    }
    impl ApiTransport for ThrottledOnce {
        fn send<'a>(&'a self, _request: ApiRequest) -> TransportFuture<'a> {
            Box::pin(async move {
                let first = self.sends.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
                Ok(ApiResponse {
                    status: if first { 429 } else { 200 },
                    body: Value::Null,
                })
            })
        }
    }

    struct NoWait;
    impl Sleeper for NoWait {
        fn sleep<'a>(
            &'a self,
            _millis: u64,
        ) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            Box::pin(async {})
        }
    }

    fn lines_for(path: &str) -> Vec<String> {
        drain()
            .into_iter()
            .filter(|line| line.contains(path))
            .collect()
    }

    /// `drain` is destructive and the ring is process-global, so the tests that
    /// read it run under one serial lock (other crate tests only record).
    /// A tokio guard is used because the reads awaited under it are async.
    async fn ring_lock() -> tokio::sync::MutexGuard<'static, ()> {
        static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        LOCK.lock().await
    }

    /// DIAG-2: one read records method/path/status/attempts/elapsed only — the
    /// query values and headers never reach the ring.
    #[tokio::test]
    async fn diag2_api_line_has_no_query_or_secret() {
        let _serial = ring_lock().await;
        let mut request = request(
            "GET",
            "/diag2/noquery",
            vec![("ids".to_owned(), "secret123".to_owned())],
            None,
        );
        request.headers.push((
            "authorization".to_owned(),
            SecretText::new("Bearer secret-token"),
        ));
        let client: Client<_, TokioSleeper> = Client::new(FixedStatus(200));
        client.read(request).await.unwrap();

        let lines = lines_for("/diag2/noquery");
        assert_eq!(lines.len(), 1, "one line per read: {lines:?}");
        let line = &lines[0];
        assert!(line.contains("method=GET"), "{line}");
        assert!(line.contains("path=/diag2/noquery"), "{line}");
        assert!(line.contains("status=200"), "{line}");
        assert!(line.contains("attempts=1"), "{line}");
        assert!(line.contains("backoff_ms="), "{line}");
        assert!(line.contains("elapsed_ms="), "{line}");
        assert!(!line.contains("secret123"), "{line}");
        assert!(!line.contains("token"), "{line}");
        assert!(!line.contains('?'), "{line}");
    }

    /// DIAG-2: a 429 retry is one line with the attempt count and the slept
    /// back-off; the final status is the one the call returned.
    #[tokio::test]
    async fn diag2_api_line_counts_retries_and_backoff() {
        let _serial = ring_lock().await;
        let client = Client::with_sleeper(ThrottledOnce::default(), NoWait);
        client
            .read(request("GET", "/diag2/retry", vec![], None))
            .await
            .unwrap();

        let lines = lines_for("/diag2/retry");
        assert_eq!(lines.len(), 1, "one line per read: {lines:?}");
        let line = &lines[0];
        assert!(line.contains("status=200"), "{line}");
        assert!(line.contains("attempts=2"), "{line}");
        let backoff = line
            .split("backoff_ms=")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or_else(|| panic!("backoff_ms missing: {line}"));
        assert!(
            backoff < 1_000,
            "no-wait sleeper must not bill back-off: {line}"
        );
    }

    /// LIB-R1-3: a failed read records PikPak's own `error` code on the `[api]`
    /// line, so a 4xx that collapsed into `invalid_input` still names its cause
    /// (the `error_description` text never reaches the line).
    #[tokio::test]
    async fn failed_read_logs_server_code() {
        let _serial = ring_lock().await;
        let body = serde_json::json!({
            "error": "quota_scope_invalid",
            "error_description": "secret-description-text",
        });
        let client = Client::with_sleeper(FixedReply(400, body), NoWait);
        let error = client
            .read(request("GET", "/diag2/fail", vec![], None))
            .await
            .unwrap_err();
        assert_eq!(error, mypikpak_domain::error::DomainError::InvalidInput);

        let lines = lines_for("/diag2/fail");
        assert_eq!(lines.len(), 1, "one line per read: {lines:?}");
        let line = &lines[0];
        assert!(line.contains("status=400"), "{line}");
        assert!(line.contains("server_code=quota_scope_invalid"), "{line}");
        assert!(!line.contains("secret-description-text"), "{line}");
    }

    /// FB-24: the numeric `error_code` is logged on the failed read line so a
    /// future live response can be read from the log without classifying it.
    #[tokio::test]
    async fn failed_read_logs_numeric_error_code() {
        let _serial = ring_lock().await;
        let body = serde_json::json!({
            "error": "invalid_argument",
            "error_code": 1001,
            "error_description": "secret-description-text",
        });
        let client = Client::with_sleeper(FixedReply(400, body), NoWait);
        let error = client
            .read(request("GET", "/diag2/fail-code", vec![], None))
            .await
            .unwrap_err();
        assert_eq!(error, mypikpak_domain::error::DomainError::InvalidInput);

        let lines = lines_for("/diag2/fail-code");
        assert_eq!(lines.len(), 1, "one line per read: {lines:?}");
        let line = &lines[0];
        assert!(line.contains("status=400"), "{line}");
        assert!(line.contains("server_code=invalid_argument"), "{line}");
        assert!(line.contains("server_error_code=1001"), "{line}");
        assert!(!line.contains("secret-description-text"), "{line}");
    }

    /// FB-24: the numeric `error_code` is logged on the failed write line too.
    #[tokio::test]
    async fn failed_write_logs_numeric_error_code() {
        let _serial = ring_lock().await;
        let body = serde_json::json!({
            "error": "invalid_argument",
            "error_code": 601,
            "error_description": "secret-description-text",
        });
        let client = Client::with_sleeper(FixedReply(400, body), NoWait);
        let failed = client
            .send_write_detailed(request("POST", "/diag2/fail-write-code", vec![], None))
            .await;
        assert!(failed.is_err(), "write must fail");
        let Err(failure) = failed else {
            panic!("write must fail");
        };
        assert_eq!(
            failure.error,
            mypikpak_domain::error::DomainError::InvalidInput
        );

        let lines = lines_for("/diag2/fail-write-code");
        assert_eq!(lines.len(), 1, "one line per write: {lines:?}");
        let line = &lines[0];
        assert!(line.contains("status=400"), "{line}");
        assert!(line.contains("server_code=invalid_argument"), "{line}");
        assert!(line.contains("server_error_code=601"), "{line}");
        assert!(!line.contains("secret-description-text"), "{line}");
    }
}

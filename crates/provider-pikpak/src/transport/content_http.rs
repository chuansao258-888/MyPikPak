use std::collections::VecDeque;

use bytes::Bytes;
use futures_util::{Stream, StreamExt};

use crate::transport::{
    ContentBody, ContentBodyFuture, ContentResponse, ContentTransport, SecretText, TransportError,
    content_failure::cause,
};

/// PERF-F18b: accumulate at least this much before handing a chunk up, so a
/// gigabyte request never buffers whole and small TCP segments are not
/// forwarded one syscall at a time.
const MIN_CHUNK_BYTES: usize = crate::transport::tuning::MIN_CHUNK_BYTES;

/// PV-20/PV-28: direct-link byte plane. Deliberately carries no account
/// headers and no captcha — a signed URL is the only credential it knows.
pub struct HttpContentTransport {
    planes: std::sync::Arc<super::planes::Planes>,
}

impl std::fmt::Debug for HttpContentTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HttpContentTransport { client }")
    }
}

impl HttpContentTransport {
    pub fn new() -> Result<Self, TransportError> {
        // No overall timeout: range reads stream gigabytes; the caller stops
        // the transfer by dropping the body (stream cancellation).
        // TRF-D01: the 60 s read-idle bound still catches a server that accepts
        // the connection and never answers, and surfaces as the same
        // retryable transport failure any other dead read does.
        Ok(Self {
            planes: super::planes::Planes::system().map_err(|_| TransportError)?,
        })
    }
    pub fn with_planes(planes: std::sync::Arc<super::planes::Planes>) -> Self {
        Self { planes }
    }
}

impl ContentTransport for HttpContentTransport {
    fn get_range<'a>(
        &'a self,
        url: &'a SecretText,
        offset: u64,
        max_len: u64,
    ) -> crate::transport::ContentFuture<'a> {
        Box::pin(async move {
            let end = offset.saturating_add(max_len.saturating_sub(1));
            let parsed = match url.expose().parse::<reqwest::Url>() {
                Ok(parsed) => parsed,
                Err(_) => {
                    crate::thumb_diag::record("content url_parse_failed".to_owned());
                    return Err(TransportError);
                }
            };
            let host = parsed.host_str().unwrap_or("?").to_owned();
            let range = format!("{offset}-{end}");
            let client = self.planes.client(super::planes::Plane::Content);
            let response = match client
                .get(parsed)
                .header("range", format!("bytes={range}"))
                .send()
                .await
            {
                Ok(response) => response,
                Err(error) => {
                    let cause = cause(&error);
                    crate::diag::record(format!(
                        "content stage=send host={host} range={range} bytes=0 cause={cause}"
                    ));
                    return Err(TransportError);
                }
            };
            let status = response.status().as_u16();
            if super::classify::is_rejection_status(status) {
                crate::thumb_diag::record(format!(
                    "content http host={host} range={range} status={status}"
                ));
            }
            let content_range = response
                .headers()
                .get("content-range")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let content_length = response
                .headers()
                .get("content-length")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse().ok());
            let diag_host = host;
            let diag_range = range;
            let mut received: u64 = 0;
            let stream = response
                .bytes_stream()
                .map(move |chunk| match chunk {
                    Ok(bytes) => {
                        received = received.saturating_add(bytes.len() as u64);
                        Ok(bytes)
                    }
                    Err(error) => {
                        let cause = cause(&error);
                        crate::diag::record(format!(
                            "content stage=body host={diag_host} range={diag_range} bytes={received} cause={cause}"
                        ));
                        Err(TransportError)
                    }
                })
                .boxed();
            Ok(ContentResponse {
                status,
                content_range,
                content_length,
                body: Box::new(StreamBody::new(stream)),
            })
        })
    }
}

/// Anonymous streaming requests for public part downloads.
pub struct AnonymousContent {
    planes: std::sync::Arc<super::planes::Planes>,
}

pub struct AnonymousResponse {
    pub status: u16,
    pub location: Option<String>,
    pub content_range: Option<String>,
    pub body: AnonymousBody,
}

pub struct AnonymousBody(reqwest::Response);

impl AnonymousContent {
    pub fn new(planes: std::sync::Arc<super::planes::Planes>) -> Self {
        Self { planes }
    }

    /// The request contains only a range header when resuming.
    pub fn request(&self, address: &str, from: u64) -> Result<reqwest::Request, TransportError> {
        let client = self.planes.client(super::planes::Plane::Content);
        let mut request = client.get(address);
        if from > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={from}-"));
        }
        request.build().map_err(|_| TransportError)
    }

    pub async fn get(&self, address: &str, from: u64) -> Result<AnonymousResponse, TransportError> {
        let request = self.request(address, from)?;
        let response = self
            .planes
            .client(super::planes::Plane::Content)
            .execute(request)
            .await
            .map_err(|_| TransportError)?;
        let header = |name| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        Ok(AnonymousResponse {
            status: response.status().as_u16(),
            location: header(reqwest::header::LOCATION),
            content_range: header(reqwest::header::CONTENT_RANGE),
            body: AnonymousBody(response),
        })
    }
}

impl AnonymousBody {
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, TransportError> {
        self.0
            .chunk()
            .await
            .map(|chunk| chunk.map(|bytes| bytes.to_vec()))
            .map_err(|_| TransportError)
    }
}

type ContentStream = std::pin::Pin<Box<dyn Stream<Item = Result<Bytes, TransportError>> + Send>>;

/// Held source segments, front first; `pending_len` mirrors their total.
struct StreamBody {
    stream: ContentStream,
    pending: VecDeque<Bytes>,
    pending_len: usize,
    finished: bool,
    failed: bool,
}

impl StreamBody {
    fn new(stream: ContentStream) -> Self {
        Self {
            stream,
            pending: VecDeque::new(),
            pending_len: 0,
            finished: false,
            failed: false,
        }
    }

    fn push(&mut self, chunk: Bytes) {
        if !chunk.is_empty() {
            self.pending_len += chunk.len();
            self.pending.push_back(chunk);
        }
    }

    fn pop_front(&mut self) -> Option<Bytes> {
        let chunk = self.pending.pop_front();
        self.pending_len -= chunk.as_ref().map_or(0, Bytes::len);
        chunk
    }

    fn unshift(&mut self, rest: Bytes) {
        self.pending_len += rest.len();
        self.pending.push_front(rest);
    }

    fn emit(&mut self, out: Bytes, rest: Option<Bytes>) -> Bytes {
        if let Some(rest) = rest {
            self.unshift(rest);
        }
        out
    }
}

impl ContentBody for StreamBody {
    fn next(&mut self, max_len: usize) -> ContentBodyFuture<'_> {
        Box::pin(async move {
            if max_len == 0 {
                return Ok(Some(Bytes::new()));
            }
            // Draw at least the smaller of the request and the floor, so a
            // huge `max_len` cannot turn this buffer into the whole body.
            let target = max_len.min(MIN_CHUNK_BYTES);
            while self.pending_len < target && !self.finished && !self.failed {
                match self.stream.next().await {
                    Some(Ok(chunk)) => self.push(chunk),
                    Some(Err(_)) => self.failed = true,
                    None => self.finished = true,
                }
            }
            if self.pending_len == 0 {
                if self.failed {
                    return Err(TransportError);
                }
                return Ok(if self.finished {
                    None
                } else {
                    Some(Bytes::new())
                });
            }
            let take = self.pending_len.min(max_len);
            if take <= self.pending[0].len() {
                // Zero-copy fast path: hand out a slice (or the whole head
                // segment) of the already-owned buffer.
                let head = self.pop_front().ok_or(TransportError)?;
                if head.len() == take {
                    return Ok(Some(self.emit(head, None)));
                }
                let out = head.slice(..take);
                let rest = head.slice(take..);
                return Ok(Some(self.emit(out, Some(rest))));
            }
            // Several small segments: one coalescing copy (was two before
            // PERF-F18b: buffer-extend plus per-read re-slice).
            let mut out: Vec<u8> = Vec::with_capacity(take);
            while out.len() < take {
                let head = self.pop_front().ok_or(TransportError)?;
                let need = take - out.len();
                if head.len() <= need {
                    out.extend_from_slice(&head);
                } else {
                    out.extend_from_slice(&head[..need]);
                    // CS-B: the re-queued remainder is pending again, so it must
                    // re-enter `pending_len` exactly like `emit` does. Leaving it
                    // out undercounted the buffer, and the next read then drove
                    // `pending_len` below zero (release wrap, then the `expect`
                    // panic on the real log).
                    self.unshift(head.slice(need..));
                }
            }
            Ok(Some(Bytes::from(out)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::stream;

    fn filled(len: usize, marker: u8) -> Bytes {
        Bytes::from(vec![marker; len])
    }

    fn body_from(chunks: Vec<Result<Bytes, TransportError>>) -> StreamBody {
        StreamBody::new(stream::iter(chunks).boxed())
    }

    #[tokio::test]
    async fn a_source_segment_at_least_256kib_is_yielded_whole_and_without_copying() {
        let source = filled(MIN_CHUNK_BYTES, 0x5A);
        let expected_ptr = source.as_ptr();
        let mut body = body_from(vec![Ok(source.clone()), Ok(filled(MIN_CHUNK_BYTES, 0xA5))]);
        let chunk = body.next(4 * MIN_CHUNK_BYTES).await.unwrap().unwrap();
        assert_eq!(chunk.len(), MIN_CHUNK_BYTES);
        assert!(
            std::ptr::eq(chunk.as_ptr(), expected_ptr),
            "chunk must alias the source buffer"
        );
    }

    #[tokio::test]
    async fn small_segments_accumulate_to_the_floor_then_flow_in_order() {
        let mut body = body_from(vec![
            Ok(filled(64 * 1024, 1)),
            Ok(filled(64 * 1024, 2)),
            Ok(filled(64 * 1024, 3)),
            Ok(filled(64 * 1024, 4)),
            Ok(filled(64 * 1024, 5)),
        ]);
        let chunk = body.next(8 * MIN_CHUNK_BYTES).await.unwrap().unwrap();
        assert_eq!(
            chunk.len(),
            MIN_CHUNK_BYTES,
            "stop at the floor, not the request"
        );
        assert!(chunk.iter().all(|&b| b == 1 || b == 2 || b == 3 || b == 4));
        // The un-delivered fifth segment is still buffered and comes out next.
        let rest = body.next(MIN_CHUNK_BYTES).await.unwrap().unwrap();
        assert_eq!(rest.len(), 64 * 1024);
        assert!(rest.iter().all(|&b| b == 5));
    }

    #[tokio::test]
    async fn cs_coalesce_partial_head_keeps_pending_len() {
        // CS-B: 64 KiB segments read with an unaligned length exercise the
        // coalescing path, which re-queues a partially consumed head. The
        // counter must follow the buffer, or a later read underflows it and
        // pulls bytes that are no longer there.
        const SEGMENT: usize = 64 * 1024;
        const READ: usize = 100_000;
        let segments = 5u8;
        let mut body = body_from(
            (1..=segments)
                .map(|marker| Ok(filled(SEGMENT, marker)))
                .collect(),
        );
        let mut offset = 0usize;
        loop {
            let Some(chunk) = body.next(READ).await.unwrap() else {
                break;
            };
            assert!(!chunk.is_empty(), "a read before the end yields bytes");
            for (index, byte) in chunk.iter().enumerate() {
                assert_eq!(
                    *byte,
                    ((offset + index) / SEGMENT + 1) as u8,
                    "segments are delivered in order at byte {offset}+{index}"
                );
            }
            offset += chunk.len();
            assert_eq!(
                body.pending_len,
                body.pending.iter().map(Bytes::len).sum::<usize>(),
                "pending_len mirrors the held buffer after every read"
            );
        }
        assert_eq!(offset, segments as usize * SEGMENT, "the whole body");
        assert_eq!(body.pending_len, 0);
    }

    #[tokio::test]
    async fn a_small_request_splits_the_head_segment_without_copying() {
        let source = filled(MIN_CHUNK_BYTES, 0x77);
        let expected_ptr = source.as_ptr();
        let mut body = body_from(vec![Ok(source)]);
        let probe = body.next(1).await.unwrap().unwrap();
        assert_eq!(probe.len(), 1);
        assert!(std::ptr::eq(probe.as_ptr(), expected_ptr));
        let remainder = body.next(MIN_CHUNK_BYTES).await.unwrap().unwrap();
        assert_eq!(remainder.len(), MIN_CHUNK_BYTES - 1);
    }

    #[tokio::test]
    async fn zero_length_request_and_clean_end_match_the_old_contract() {
        let mut body = body_from(vec![Ok(filled(16, 9))]);
        assert_eq!(body.next(0).await.unwrap().unwrap().len(), 0);
        let chunk = body.next(64).await.unwrap().unwrap();
        assert_eq!(chunk.len(), 16);
        assert!(body.next(64).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_failed_stream_delivers_buffered_bytes_then_errors() {
        let mut body = body_from(vec![Ok(filled(4096, 8)), Err(TransportError)]);
        let chunk = body.next(MIN_CHUNK_BYTES).await.unwrap().unwrap();
        assert_eq!(chunk.len(), 4096);
        assert!(body.next(64).await.is_err());
        assert!(body.next(64).await.is_err(), "the failure is sticky");
    }

    #[tokio::test]
    async fn pln_3_short_body_logs_one_redacted_content_line() {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_millis(5_000)))
                .unwrap();
            let mut buf = [0u8; 512];
            let mut request = String::new();
            while !request.contains("\r\n\r\n") {
                let n = socket.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                request.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            let head = b"HTTP/1.1 200 OK\r\nContent-Length: 4096\r\nConnection: close\r\n\r\n";
            socket.write_all(head).unwrap();
            socket.write_all(&[0x5A; 128]).unwrap();
            socket.flush().unwrap();
        });

        let planes =
            crate::transport::planes::Planes::new(&crate::transport::proxy::ProxyRule::Direct)
                .unwrap();
        let transport = HttpContentTransport::with_planes(planes);
        let offset = 9_876_543u64;
        let max_len = 4_242u64;
        let url = SecretText::new(format!(
            "http://127.0.0.1:{port}/secret-path-pln3?token=query-secret-pln3"
        ));
        let response = transport.get_range(&url, offset, max_len).await.unwrap();
        assert_eq!(response.status, 200);
        let mut body = response.body;
        let mut received = 0usize;
        loop {
            match body.next(64 * 1024).await {
                Ok(Some(chunk)) => received += chunk.len(),
                Ok(None) => panic!("the short body must fail"),
                Err(_) => break,
            }
        }
        assert_eq!(received, 128);
        server.join().unwrap();

        let mut lines = Vec::new();
        lines.extend(crate::diag::drain());
        lines.extend(crate::thumb_diag::drain());
        lines.extend(crate::api_diag::drain());
        let range = format!("range={offset}-{}", offset + max_len - 1);
        let own: Vec<&String> = lines.iter().filter(|line| line.contains(&range)).collect();
        assert_eq!(own.len(), 1, "one content line per failure: {lines:?}");
        let line = own[0];
        assert!(
            line.starts_with("content stage=body host=127.0.0.1 "),
            "{line}"
        );
        assert!(line.contains(&range), "{line}");
        assert!(line.contains("bytes=128"), "{line}");
        assert!(line.contains("cause=closed_early"), "{line}");
        for line in &lines {
            assert!(!line.contains("secret-path-pln3"), "{line}");
            assert!(!line.contains("query-secret-pln3"), "{line}");
        }
    }
}

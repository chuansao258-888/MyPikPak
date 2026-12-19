use std::collections::VecDeque;

use bytes::Bytes;
use futures_util::{Stream, StreamExt};

use crate::transport::{
    ContentBody, ContentBodyFuture, ContentResponse, ContentTransport, SecretText, TransportError,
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
            // diag/thumb-fetch: the fixed 2 MiB window is the thumbnail budget
            // (drive_thumbs THUMBNAIL_MAX_BYTES); any other max_len is media
            // streaming/download traffic, which must not be logged here.
            let is_thumb = max_len == mypikpak_domain::limits::THUMBNAIL_MAX_BYTES;
            let parsed = match url.expose().parse::<reqwest::Url>() {
                Ok(parsed) => parsed,
                Err(_) => {
                    if is_thumb {
                        crate::thumb_diag::record("thumbdiag url_parse_failed".to_owned());
                    }
                    return Err(TransportError);
                }
            };
            let host = parsed.host_str().unwrap_or("?").to_owned();
            let range = format!("bytes={offset}-{end}");
            let client = self.planes.client(super::planes::Plane::Content);
            let response = match client
                .get(parsed)
                .header("range", range.clone())
                .send()
                .await
            {
                Ok(response) => response,
                Err(error) => {
                    if is_thumb {
                        crate::thumb_diag::record(format!(
                            "thumbdiag send host={host} range={range} kind={}",
                            crate::thumb_diag::kind(&error)
                        ));
                    }
                    return Err(TransportError);
                }
            };
            let status = response.status().as_u16();
            if is_thumb && super::classify::is_rejection_status(status) {
                crate::thumb_diag::record(format!(
                    "thumbdiag http host={host} range={range} status={status}"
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
            let diag_host = host.clone();
            let diag_range = range.clone();
            let stream = response
                .bytes_stream()
                .map(move |chunk| {
                    chunk.map_err(|error| {
                        if is_thumb {
                            crate::thumb_diag::record(format!(
                                "thumbdiag body host={diag_host} range={diag_range} kind={}",
                                crate::thumb_diag::kind(&error)
                            ));
                        }
                        TransportError
                    })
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
}

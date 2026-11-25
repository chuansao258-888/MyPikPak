use futures_util::StreamExt;

use crate::transport::{
    ContentBody, ContentBodyFuture, ContentResponse, ContentTransport, SecretText, TransportError,
};

/// PV-20/PV-28: direct-link byte plane. Deliberately carries no account
/// headers and no captcha — a signed URL is the only credential it knows.
pub struct HttpContentTransport {
    client: reqwest::Client,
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
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|_| TransportError)?;
        Ok(Self { client })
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
            let parsed = url
                .expose()
                .parse::<reqwest::Url>()
                .map_err(|_| TransportError)?;
            let response = self
                .client
                .get(parsed)
                .header("range", format!("bytes={offset}-{end}"))
                .send()
                .await
                .map_err(|_| TransportError)?;
            let status = response.status().as_u16();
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
            Ok(ContentResponse {
                status,
                content_range,
                content_length,
                body: Box::new(StreamBody {
                    stream: Box::pin(response.bytes_stream()),
                    buffered: Vec::new(),
                    cursor: 0,
                    finished: false,
                    failed: false,
                }),
            })
        })
    }
}

struct StreamBody {
    stream: std::pin::Pin<
        Box<dyn futures_util::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>,
    >,
    buffered: Vec<u8>,
    cursor: usize,
    finished: bool,
    failed: bool,
}

impl ContentBody for StreamBody {
    fn next(&mut self, max_len: usize) -> ContentBodyFuture<'_> {
        Box::pin(async move {
            if max_len == 0 {
                return Ok(Some(Vec::new()));
            }
            while self.buffered.len() - self.cursor < max_len && !self.finished && !self.failed {
                match self.stream.next().await {
                    Some(Ok(chunk)) => self.buffered.extend_from_slice(&chunk),
                    Some(Err(_)) => self.failed = true,
                    None => self.finished = true,
                }
            }
            let available = self.buffered.len() - self.cursor;
            if available == 0 {
                if self.failed {
                    return Err(TransportError);
                }
                return Ok(if self.finished {
                    None
                } else {
                    Some(Vec::new())
                });
            }
            let take = available.min(max_len);
            let out = self.buffered[self.cursor..self.cursor + take].to_vec();
            self.cursor += take;
            if self.cursor == self.buffered.len() {
                self.buffered.clear();
                self.cursor = 0;
            }
            Ok(Some(out))
        })
    }
}

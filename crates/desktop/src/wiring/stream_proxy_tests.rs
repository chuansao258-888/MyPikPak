use mypikpak_provider_pikpak::{ContentBodyFuture, ContentFuture, ContentResponse};

use super::*;

struct MemBody {
    data: Vec<u8>,
    pos: usize,
}

impl ContentBody for MemBody {
    fn next(&mut self, max_bytes: usize) -> ContentBodyFuture<'_> {
        Box::pin(async move {
            if self.pos >= self.data.len() {
                return Ok(None);
            }
            let end = (self.pos + max_bytes).min(self.data.len());
            let chunk = self.data[self.pos..end].to_vec();
            self.pos = end;
            Ok(Some(chunk.into()))
        })
    }
}

#[derive(Clone, Copy)]
enum FaultMode {
    Normal,
    IgnoreRange200,
    ShortFirstChunkOnce,
}

struct MockContent {
    data: Arc<Vec<u8>>,
    in_flight: Arc<AtomicUsize>,
    peak_in_flight: Arc<AtomicUsize>,
    mode: FaultMode,
    short_triggered: Arc<AtomicBool>,
    delay_ms: u64,
}

impl ContentTransport for MockContent {
    fn get_range<'a>(
        &'a self,
        _url: &'a SecretText,
        offset: u64,
        max_len: u64,
    ) -> ContentFuture<'a> {
        let data = Arc::clone(&self.data);
        let in_flight = Arc::clone(&self.in_flight);
        let peak = Arc::clone(&self.peak_in_flight);
        let mode = self.mode;
        let short_triggered = Arc::clone(&self.short_triggered);
        let delay_ms = self.delay_ms;
        Box::pin(async move {
            let cur = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(cur, Ordering::SeqCst);
            if delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            let total = data.len() as u64;
            let start = offset.min(total) as usize;
            let mut end = offset.saturating_add(max_len).min(total) as usize;
            let (status, content_range) = match mode {
                FaultMode::IgnoreRange200 => (200, None),
                FaultMode::ShortFirstChunkOnce
                    if max_len > 1 && !short_triggered.swap(true, Ordering::SeqCst) =>
                {
                    end = (start + 128).min(end);
                    (
                        206,
                        Some(format!(
                            "bytes {}-{}/{}",
                            start,
                            end.saturating_sub(1),
                            total
                        )),
                    )
                }
                _ => (
                    206,
                    Some(format!(
                        "bytes {}-{}/{}",
                        start,
                        end.saturating_sub(1),
                        total
                    )),
                ),
            };
            let slice = data[start..end].to_vec();
            in_flight.fetch_sub(1, Ordering::SeqCst);
            Ok(ContentResponse {
                status,
                content_range,
                content_length: Some(slice.len() as u64),
                body: Box::new(MemBody {
                    data: slice,
                    pos: 0,
                }),
            })
        })
    }
}

async fn http_req(method: &str, url: &str, range: Option<&str>) -> (String, Vec<u8>) {
    let rest = url.strip_prefix("http://").unwrap();
    let (addr, path) = rest.split_once('/').unwrap();
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("{method} /{path} HTTP/1.1\r\nHost: {addr}\r\n");
    if let Some(r) = range {
        req.push_str(&format!("Range: {r}\r\n"));
    }
    req.push_str("Connection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let split = find_header_end(&raw).unwrap();
    (
        String::from_utf8_lossy(&raw[..split]).into_owned(),
        raw[split..].to_vec(),
    )
}

#[test]
fn should_proxy_skips_playlists_subtitles_and_local_paths() {
    assert!(StreamProxy::should_proxy(
        "https://dl-a10b-1533.mypikpak.com/download/video.mp4?fid=1"
    ));
    assert!(!StreamProxy::should_proxy(
        "https://cdn.example.com/live/index.m3u8?token=abc"
    ));
    assert!(!StreamProxy::should_proxy(
        "https://cdn.example.com/sub/en.srt"
    ));
    assert!(!StreamProxy::should_proxy("C:\\Videos\\sample.mp4"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn proxy_serves_parallel_ranges_head_seeks_and_reuses_token() {
    let total = 5 * 1024 * 1024 + 1234;
    let payload: Vec<u8> = (0..total).map(|i| (i % 251) as u8).collect();
    let peak = Arc::new(AtomicUsize::new(0));
    let mock = Arc::new(MockContent {
        data: Arc::new(payload.clone()),
        in_flight: Arc::new(AtomicUsize::new(0)),
        peak_in_flight: Arc::clone(&peak),
        mode: FaultMode::Normal,
        short_triggered: Arc::new(AtomicBool::new(false)),
        delay_ms: 15,
    });
    let proxy = StreamProxy::start(mock).expect("proxy starts");
    let url1 = proxy
        .register(SecretText::new(
            "https://dl-test.mypikpak.com/movie.mp4".to_owned(),
        ))
        .expect("register stream");
    let url2 = proxy
        .register(SecretText::new(
            "https://dl-test.mypikpak.com/movie.mp4".to_owned(),
        ))
        .expect("reuse stream");
    assert_eq!(url1, url2);

    let (head_headers, head_body) = http_req("HEAD", &url1, None).await;
    assert!(head_headers.starts_with("HTTP/1.1 200 OK"));
    assert!(head_body.is_empty());

    let (headers, body) = http_req("GET", &url1, Some("bytes=0-")).await;
    assert!(headers.starts_with("HTTP/1.1 206 Partial Content"));
    assert_eq!(body.len(), payload.len());
    assert_eq!(body, payload);
    let p = peak.load(Ordering::SeqCst);
    assert!((2..=STREAM_MAX_CONCURRENT_PREFETCH + STREAM_MAX_CONCURRENT_DEMAND).contains(&p));

    let seek_start = 3 * 1024 * 1024 + 77;
    let seek_end = seek_start + 4096;
    let (seek_headers, seek_body) = http_req(
        "GET",
        &url1,
        Some(&format!("bytes={seek_start}-{seek_end}")),
    )
    .await;
    assert!(seek_headers.starts_with("HTTP/1.1 206 Partial Content"));
    assert_eq!(seek_body, payload[seek_start..=seek_end]);

    let (suffix_headers, suffix_body) = http_req("GET", &url1, Some("bytes=-512")).await;
    assert!(suffix_headers.starts_with("HTTP/1.1 206 Partial Content"));
    assert_eq!(suffix_body, payload[payload.len() - 512..]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn proxy_rejects_range_ignoring_200_and_retries_short_body() {
    let payload: Vec<u8> = (0..300_000).map(|i| (i % 251) as u8).collect();
    let mock_200 = Arc::new(MockContent {
        data: Arc::new(payload.clone()),
        in_flight: Arc::new(AtomicUsize::new(0)),
        peak_in_flight: Arc::new(AtomicUsize::new(0)),
        mode: FaultMode::IgnoreRange200,
        short_triggered: Arc::new(AtomicBool::new(false)),
        delay_ms: 0,
    });
    let proxy_200 = StreamProxy::start(mock_200).expect("proxy starts");
    let url_200 = proxy_200
        .register(SecretText::new(
            "https://dl-test.mypikpak.com/200.mp4".to_owned(),
        ))
        .unwrap();
    let (headers_200, _) = http_req("GET", &url_200, Some("bytes=0-100")).await;
    assert!(headers_200.starts_with("HTTP/1.1 502 Bad Gateway"));

    let mock_short = Arc::new(MockContent {
        data: Arc::new(payload.clone()),
        in_flight: Arc::new(AtomicUsize::new(0)),
        peak_in_flight: Arc::new(AtomicUsize::new(0)),
        mode: FaultMode::ShortFirstChunkOnce,
        short_triggered: Arc::new(AtomicBool::new(false)),
        delay_ms: 0,
    });
    let proxy_short = StreamProxy::start(mock_short).expect("proxy starts");
    let url_short = proxy_short
        .register(SecretText::new(
            "https://dl-test.mypikpak.com/short.mp4".to_owned(),
        ))
        .unwrap();
    let (headers_short, body_short) = http_req("GET", &url_short, Some("bytes=0-")).await;
    assert!(headers_short.starts_with("HTTP/1.1 206 Partial Content"));
    assert_eq!(body_short, payload);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn in_flight_chunk_wait_never_misses_synchronous_finish() {
    for _ in 0..200 {
        let flight = Arc::new(InFlightChunk::new(false));
        let producer = Arc::clone(&flight);
        let task = tokio::spawn(async move {
            producer.finish(Ok(Arc::from([7u8; 4].as_slice())));
        });
        let res = tokio::time::timeout(Duration::from_secs(2), flight.wait())
            .await
            .expect("wait must not deadlock")
            .expect("chunk ok");
        assert_eq!(&*res, &[7u8; 4]);
        task.await.unwrap();
    }
}

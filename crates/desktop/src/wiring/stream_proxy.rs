//! Local loopback multi-connection HTTP Range proxy for `libmpv` video playback.
//!
//! PikPak direct video links (`dl-*.mypikpak.com`) are often throttled per TCP
//! connection, while `libmpv`/FFmpeg opens only a single connection per stream.
//! This proxy listens on `127.0.0.1:0` with opaque per-stream tokens and serves
//! HTTP/1.1 `206 Partial Content` backed by a parallel 2 MiB sliding-window
//! chunk prefetcher over `ContentTransport` (reusing the app's pooled `reqwest`
//! client and proxy settings).

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_provider_pikpak::{ContentBody, ContentTransport, SecretText};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{Notify, Semaphore},
    task::AbortHandle,
};

use crate::platform::diag::{self, LogLevel};

const CHUNK_SIZE: u64 = 2 * 1024 * 1024;
const PREFETCH_AHEAD: u64 = 5;
const MAX_CONCURRENT_PREFETCH: usize = 5;
const MAX_CONCURRENT_DEMAND: usize = 2;
const MAX_CACHED_CHUNKS: usize = 20;
const MAX_STREAMS: usize = 6;
const MAX_CONCURRENT_CONNECTIONS: usize = 32;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(15);
const SOCKET_WRITE_TIMEOUT: Duration = Duration::from_secs(30);

type StreamTable = Arc<Mutex<VecDeque<(String, Arc<StreamEntry>)>>>;

pub struct StreamProxy {
    port: u16,
    content: Arc<dyn ContentTransport>,
    streams: StreamTable,
    alive: Arc<AtomicBool>,
    shutdown: Arc<Notify>,
}

impl Drop for StreamProxy {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
        self.shutdown.notify_waiters();
    }
}

impl StreamProxy {
    /// Starts the loopback listener on the active Tokio runtime. Returns `None`
    /// if no runtime is active or bind fails (callers fall back to direct URLs).
    pub fn start(content: Arc<dyn ContentTransport>) -> Option<Arc<Self>> {
        let handle = tokio::runtime::Handle::try_current().ok()?;
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
        std_listener.set_nonblocking(true).ok()?;
        let port = std_listener.local_addr().ok()?.port();
        let _guard = handle.enter();
        let listener = TcpListener::from_std(std_listener).ok()?;
        let streams: StreamTable = Arc::new(Mutex::new(VecDeque::new()));
        let alive = Arc::new(AtomicBool::new(true));
        let shutdown = Arc::new(Notify::new());
        let proxy = Arc::new(Self {
            port,
            content,
            streams: Arc::clone(&streams),
            alive: Arc::clone(&alive),
            shutdown: Arc::clone(&shutdown),
        });
        diag::log_line(
            LogLevel::Info,
            "stream_proxy",
            &format!("listening on 127.0.0.1:{port}"),
        );
        handle.spawn(accept_loop(listener, streams, alive, shutdown));
        Some(proxy)
    }

    /// True for HTTP(S) direct media files; false for playlists/manifests,
    /// subtitle files, and local paths so `libmpv` handles them natively.
    pub fn should_proxy(url: &str) -> bool {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return false;
        }
        let path_part = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
        !matches!(
            path_part.rsplit_once('.').map(|(_, ext)| ext),
            Some("m3u8" | "m3u" | "mpd" | "ism" | "srt" | "ass" | "ssa" | "vtt")
        )
    }

    /// Registers an upstream URL under an opaque token and returns the loopback
    /// playback URL (`http://127.0.0.1:<port>/s/<token>`). Reuses an existing
    /// entry when the upstream URL is identical.
    pub fn register(&self, upstream: SecretText) -> Option<String> {
        if !self.alive.load(Ordering::SeqCst) {
            return None;
        }
        let mut guard = self.streams.lock().unwrap();
        if let Some((token, _)) = guard
            .iter()
            .find(|(_, entry)| entry.upstream.expose() == upstream.expose())
        {
            return Some(format!("http://127.0.0.1:{}/s/{token}", self.port));
        }
        let token = crate::platform::token::confirmation_token()?;
        while guard.len() >= MAX_STREAMS {
            let pos = guard
                .iter()
                .position(|(_, entry)| entry.active_conns.load(Ordering::Relaxed) == 0)?;
            if let Some((_, evicted)) = guard.remove(pos) {
                evicted.abort_all_in_flight();
            }
        }
        let entry = Arc::new(StreamEntry::new(
            upstream,
            Arc::clone(&self.content),
            CHUNK_SIZE,
        ));
        guard.push_back((token.clone(), entry));
        Some(format!("http://127.0.0.1:{}/s/{token}", self.port))
    }
}

struct InFlightChunk {
    notify: Notify,
    result: Mutex<Option<Result<Arc<[u8]>, ()>>>,
    abort: Mutex<Option<AbortHandle>>,
    is_prefetch: bool,
}

impl InFlightChunk {
    fn new(is_prefetch: bool) -> Self {
        Self {
            notify: Notify::new(),
            result: Mutex::new(None),
            abort: Mutex::new(None),
            is_prefetch,
        }
    }

    fn set_abort(&self, handle: AbortHandle) {
        *self.abort.lock().unwrap() = Some(handle);
    }

    fn abort(&self) {
        if let Some(handle) = self.abort.lock().unwrap().take() {
            handle.abort();
        }
        self.finish(Err(()));
    }

    fn finish(&self, outcome: Result<Arc<[u8]>, ()>) {
        let mut slot = self.result.lock().unwrap();
        if slot.is_none() {
            *slot = Some(outcome);
            drop(slot);
            self.notify.notify_waiters();
        }
    }

    async fn wait(&self) -> Result<Arc<[u8]>, ()> {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            // Register waiter BEFORE checking `result` to prevent lost wakeups.
            notified.as_mut().enable();
            if let Some(outcome) = self.result.lock().unwrap().clone() {
                return outcome;
            }
            notified.await;
        }
    }
}

struct FlightGuard {
    entry: Arc<StreamEntry>,
    idx: u64,
    flight: Arc<InFlightChunk>,
    finished: bool,
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        if !self.finished {
            let mut cache = self.entry.cache.lock().unwrap();
            if cache
                .in_flight
                .get(&self.idx)
                .is_some_and(|cur| Arc::ptr_eq(cur, &self.flight))
            {
                cache.in_flight.remove(&self.idx);
            }
            drop(cache);
            self.flight.finish(Err(()));
        }
    }
}

struct ActiveConnGuard(Arc<StreamEntry>);

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.0.active_conns.fetch_sub(1, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct ChunkCache {
    ready: HashMap<u64, (u64, Arc<[u8]>)>,
    in_flight: HashMap<u64, Arc<InFlightChunk>>,
}

struct StreamEntry {
    upstream: SecretText,
    content: Arc<dyn ContentTransport>,
    chunk_size: u64,
    total_size: Mutex<Option<u64>>,
    probe_lock: tokio::sync::Mutex<()>,
    cache: Mutex<ChunkCache>,
    access_seq: AtomicU64,
    active_conns: AtomicUsize,
    prefetch_sem: Arc<Semaphore>,
    demand_sem: Arc<Semaphore>,
}

impl StreamEntry {
    fn new(upstream: SecretText, content: Arc<dyn ContentTransport>, chunk_size: u64) -> Self {
        Self {
            upstream,
            content,
            chunk_size,
            total_size: Mutex::new(None),
            probe_lock: tokio::sync::Mutex::new(()),
            cache: Mutex::new(ChunkCache::default()),
            access_seq: AtomicU64::new(1),
            active_conns: AtomicUsize::new(0),
            prefetch_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_PREFETCH)),
            demand_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_DEMAND)),
        }
    }

    fn known_total_size(&self) -> Option<u64> {
        *self.total_size.lock().unwrap()
    }

    /// Fast 1-byte probe (`bytes=0-0`) so `libmpv` receives `Content-Length`
    /// and can jump to MP4 `moov` atoms in 1 RTT instead of waiting for 2 MiB.
    async fn ensure_total_size(self: &Arc<Self>) -> Result<u64, ()> {
        if let Some(total) = self.known_total_size() {
            return Ok(total);
        }
        let _guard = self.probe_lock.lock().await;
        if let Some(total) = self.known_total_size() {
            return Ok(total);
        }
        let response = self
            .content
            .get_range(&self.upstream, 0, 1)
            .await
            .map_err(|_| ())?;
        if response.status != 206 {
            diag::log_line(
                LogLevel::Warn,
                "stream_proxy",
                &format!("probe_rejected status={}", response.status),
            );
            return Err(());
        }
        let total = parse_content_range_total(response.content_range.as_deref()).ok_or(())?;
        *self.total_size.lock().unwrap() = Some(total);
        diag::log_line(
            LogLevel::Info,
            "stream_proxy",
            &format!(
                "stream_ready host={} total_bytes={total} chunks={}",
                redacted_host(self.upstream.expose()),
                total.div_ceil(self.chunk_size)
            ),
        );
        Ok(total)
    }

    fn insert_ready_locked(&self, cache: &mut ChunkCache, idx: u64, bytes: Arc<[u8]>) {
        while cache.ready.len() >= MAX_CACHED_CHUNKS && !cache.ready.contains_key(&idx) {
            if let Some((&oldest_idx, _)) = cache.ready.iter().min_by_key(|(_, (s, _))| *s) {
                cache.ready.remove(&oldest_idx);
            } else {
                break;
            }
        }
        let seq = self.access_seq.fetch_add(1, Ordering::Relaxed);
        cache.ready.insert(idx, (seq, bytes));
    }

    fn abort_all_in_flight(&self) {
        let flights: Vec<Arc<InFlightChunk>> = {
            let mut cache = self.cache.lock().unwrap();
            cache.in_flight.drain().map(|(_, f)| f).collect()
        };
        for f in flights {
            f.abort();
        }
    }

    /// Aborts background prefetch tasks far from the current playback window so
    /// a seek never queues behind stale prefetches.
    fn abort_stale_prefetches(&self, window_start: u64, window_end: u64) {
        let stale: Vec<Arc<InFlightChunk>> = {
            let mut cache = self.cache.lock().unwrap();
            let keys: Vec<u64> = cache
                .in_flight
                .iter()
                .filter(|(idx, f)| f.is_prefetch && (**idx < window_start || **idx > window_end))
                .map(|(idx, _)| *idx)
                .collect();
            keys.into_iter()
                .filter_map(|k| cache.in_flight.remove(&k))
                .collect()
        };
        for f in stale {
            f.abort();
        }
    }

    fn ensure_chunk_started(
        self: &Arc<Self>,
        idx: u64,
        total_size: u64,
        is_prefetch: bool,
    ) -> Option<Arc<InFlightChunk>> {
        let offset = idx.saturating_mul(self.chunk_size);
        if offset >= total_size {
            return None;
        }
        let len = self.chunk_size.min(total_size - offset);
        let mut cache = self.cache.lock().unwrap();
        if cache.ready.contains_key(&idx) {
            return None;
        }
        if let Some(existing) = cache.in_flight.get(&idx) {
            return Some(Arc::clone(existing));
        }
        let flight = Arc::new(InFlightChunk::new(is_prefetch));
        cache.in_flight.insert(idx, Arc::clone(&flight));
        drop(cache);

        let entry = Arc::clone(self);
        let flight_task = Arc::clone(&flight);
        let join = tokio::spawn(async move {
            let mut guard = FlightGuard {
                entry: Arc::clone(&entry),
                idx,
                flight: Arc::clone(&flight_task),
                finished: false,
            };
            let outcome = entry.fetch_chunk_with_retry(offset, len, is_prefetch).await;
            {
                let mut cache = entry.cache.lock().unwrap();
                if cache
                    .in_flight
                    .get(&idx)
                    .is_some_and(|cur| Arc::ptr_eq(cur, &flight_task))
                {
                    cache.in_flight.remove(&idx);
                }
                if let Ok(ref bytes) = outcome {
                    entry.insert_ready_locked(&mut cache, idx, Arc::clone(bytes));
                }
            }
            flight_task.finish(outcome);
            guard.finished = true;
        });
        flight.set_abort(join.abort_handle());
        Some(flight)
    }

    async fn fetch_chunk_with_retry(
        &self,
        offset: u64,
        len: u64,
        is_prefetch: bool,
    ) -> Result<Arc<[u8]>, ()> {
        let sem = if is_prefetch {
            &self.prefetch_sem
        } else {
            &self.demand_sem
        };
        let _permit = sem.acquire().await.map_err(|_| ())?;
        for attempt in 0..2 {
            match self.fetch_chunk_once(offset, len).await {
                Ok(bytes) => return Ok(Arc::from(bytes)),
                Err(reason) => {
                    diag::log_line(
                        LogLevel::Warn,
                        "stream_proxy",
                        &format!(
                            "chunk_err offset={offset} len={len} attempt={attempt} reason={reason}"
                        ),
                    );
                }
            }
        }
        Err(())
    }

    async fn fetch_chunk_once(&self, offset: u64, len: u64) -> Result<Vec<u8>, &'static str> {
        let response = self
            .content
            .get_range(&self.upstream, offset, len)
            .await
            .map_err(|_| "transport")?;
        if response.status != 206 {
            return Err("non_206_status");
        }
        if parse_content_range_start(response.content_range.as_deref()) != Some(offset) {
            return Err("range_start_mismatch");
        }
        let bytes = collect_body_bounded(response.body, len)
            .await
            .map_err(|_| "body_read")?;
        if bytes.len() as u64 != len {
            return Err("short_body");
        }
        Ok(bytes)
    }

    async fn get_chunk(self: &Arc<Self>, idx: u64, total_size: u64) -> Result<Arc<[u8]>, ()> {
        for _ in 0..3 {
            {
                let mut cache = self.cache.lock().unwrap();
                if let Some((seq, bytes)) = cache.ready.get_mut(&idx) {
                    *seq = self.access_seq.fetch_add(1, Ordering::Relaxed);
                    return Ok(Arc::clone(bytes));
                }
            }
            if let Some(flight) = self.ensure_chunk_started(idx, total_size, false) {
                return flight.wait().await;
            }
            // Chunk was in `ready` during `ensure_chunk_started`; loop to handle benign eviction race.
        }
        Err(())
    }
}

async fn accept_loop(
    listener: TcpListener,
    streams: StreamTable,
    alive: Arc<AtomicBool>,
    shutdown: Arc<Notify>,
) {
    let conn_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNECTIONS));
    loop {
        let accepted = tokio::select! {
            biased;
            _ = shutdown.notified() => break,
            res = listener.accept() => res,
        };
        let (socket, _) = match accepted {
            Ok(pair) => pair,
            Err(err) => {
                diag::log_line(LogLevel::Warn, "stream_proxy", &format!("accept_err={err}"));
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let _ = socket.set_nodelay(true);
        let Ok(permit) = Arc::clone(&conn_sem).try_acquire_owned() else {
            drop(socket);
            continue;
        };
        let streams = Arc::clone(&streams);
        tokio::spawn(async move {
            let _permit = permit;
            let _ = handle_connection(socket, streams).await;
        });
    }
    alive.store(false, Ordering::SeqCst);
}

async fn handle_connection(mut socket: TcpStream, streams: StreamTable) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(1024);
    let mut temp = [0u8; 1024];
    let header_end = tokio::time::timeout(HEADER_READ_TIMEOUT, async {
        loop {
            let n = socket.read(&mut temp).await?;
            if n == 0 {
                return Ok::<Option<usize>, std::io::Error>(None);
            }
            buf.extend_from_slice(&temp[..n]);
            if let Some(pos) = find_header_end(&buf) {
                return Ok(Some(pos));
            }
            if buf.len() > MAX_HEADER_BYTES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "headers too large",
                ));
            }
        }
    })
    .await
    .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "header timeout"))??;

    let Some(header_end) = header_end else {
        return Ok(());
    };

    let header_text = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_text.lines();
    let Some(request_line) = lines.next() else {
        write_status(&mut socket, 400, "Bad Request").await?;
        return Ok(());
    };
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    if method != "GET" && method != "HEAD" {
        write_status(&mut socket, 405, "Method Not Allowed").await?;
        return Ok(());
    }
    let Some(token) = path.strip_prefix("/s/") else {
        write_status(&mut socket, 404, "Not Found").await?;
        return Ok(());
    };
    let entry = {
        let guard = streams.lock().unwrap();
        guard
            .iter()
            .find(|(t, _)| constant_time_eq(t.as_bytes(), token.as_bytes()))
            .map(|(_, e)| Arc::clone(e))
    };
    let Some(entry) = entry else {
        write_status(&mut socket, 404, "Not Found").await?;
        return Ok(());
    };
    entry.active_conns.fetch_add(1, Ordering::Relaxed);
    let _active_guard = ActiveConnGuard(Arc::clone(&entry));

    let mut range_header: Option<String> = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("range")
        {
            range_header = Some(value.trim().to_owned());
        }
    }

    let Ok(total_size) = entry.ensure_total_size().await else {
        write_status(&mut socket, 502, "Bad Gateway").await?;
        return Ok(());
    };
    if total_size == 0 {
        let resp = "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        socket.write_all(resp.as_bytes()).await?;
        return Ok(());
    }

    let (is_partial, start, end) = match range_header.as_deref() {
        Some(raw) => match parse_range_header(raw, total_size) {
            RangeParse::Valid(s, e) => (true, s, e),
            RangeParse::Unsatisfiable => {
                let resp = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total_size}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                socket.write_all(resp.as_bytes()).await?;
                return Ok(());
            }
            RangeParse::Ignore => (false, 0, total_size - 1),
        },
        None => (false, 0, total_size - 1),
    };

    let content_len = end - start + 1;
    let headers = if is_partial {
        format!(
            "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total_size}\r\nContent-Length: {content_len}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n"
        )
    } else {
        format!(
            "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {content_len}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n"
        )
    };
    socket.write_all(headers.as_bytes()).await?;
    if method == "HEAD" {
        socket.flush().await?;
        return Ok(());
    }

    let total_chunks = total_size.div_ceil(entry.chunk_size);
    let initial_chunk = start / entry.chunk_size;
    entry.abort_stale_prefetches(initial_chunk, initial_chunk + PREFETCH_AHEAD);

    let mut pos = start;
    while pos <= end {
        let chunk_idx = pos / entry.chunk_size;
        // Start demand chunk first (uses dedicated demand_sem), then arm background prefetches.
        let _ = entry.ensure_chunk_started(chunk_idx, total_size, false);
        for ahead in 1..=PREFETCH_AHEAD {
            let target = chunk_idx + ahead;
            if target < total_chunks {
                let _ = entry.ensure_chunk_started(target, total_size, true);
            }
        }
        let Ok(chunk) = entry.get_chunk(chunk_idx, total_size).await else {
            diag::log_line(
                LogLevel::Warn,
                "stream_proxy",
                &format!(
                    "serve_abort reason=chunk_failed chunk_idx={chunk_idx} pos={pos} end={end}"
                ),
            );
            break;
        };
        let chunk_offset = (pos % entry.chunk_size) as usize;
        if chunk_offset >= chunk.len() {
            diag::log_line(
                LogLevel::Warn,
                "stream_proxy",
                &format!(
                    "serve_abort reason=short_chunk chunk_idx={chunk_idx} pos={pos} end={end}"
                ),
            );
            break;
        }
        let remaining = (end - pos + 1) as usize;
        let available = chunk.len() - chunk_offset;
        let take = remaining.min(available);
        tokio::time::timeout(
            SOCKET_WRITE_TIMEOUT,
            socket.write_all(&chunk[chunk_offset..chunk_offset + take]),
        )
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "write timeout"))??;
        pos += take as u64;
    }
    let _ = socket.flush().await;
    Ok(())
}

async fn write_status(socket: &mut TcpStream, code: u16, reason: &str) -> std::io::Result<()> {
    let resp =
        format!("HTTP/1.1 {code} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    socket.write_all(resp.as_bytes()).await
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn redacted_host(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return "unknown".to_owned();
    };
    let scheme = &url[..scheme_end];
    let after = &url[scheme_end + 3..];
    let host_port = after.split('/').next().unwrap_or("");
    let host = host_port.rsplit('@').next().unwrap_or(host_port);
    format!("{scheme}://{host}")
}

fn parse_content_range_total(content_range: Option<&str>) -> Option<u64> {
    let raw = content_range?;
    let (_, total) = raw.rsplit_once('/')?;
    total.trim().parse::<u64>().ok()
}

fn parse_content_range_start(content_range: Option<&str>) -> Option<u64> {
    let raw = content_range?.trim();
    let rest = raw.strip_prefix("bytes ")?;
    let (range_part, _) = rest.split_once('/')?;
    let (start_s, _) = range_part.split_once('-')?;
    start_s.trim().parse::<u64>().ok()
}

enum RangeParse {
    Valid(u64, u64),
    Unsatisfiable,
    Ignore,
}

fn parse_range_header(header: &str, total: u64) -> RangeParse {
    let Some(spec) = header.strip_prefix("bytes=") else {
        return RangeParse::Ignore;
    };
    if spec.contains(',') {
        return RangeParse::Unsatisfiable;
    }
    let Some((start_s, end_s)) = spec.trim().split_once('-') else {
        return RangeParse::Ignore;
    };
    if start_s.is_empty() {
        let Ok(suffix) = end_s.parse::<u64>() else {
            return RangeParse::Ignore;
        };
        if suffix == 0 {
            return RangeParse::Unsatisfiable;
        }
        let start = total.saturating_sub(suffix);
        RangeParse::Valid(start, total - 1)
    } else {
        let Ok(start) = start_s.parse::<u64>() else {
            return RangeParse::Ignore;
        };
        if start >= total {
            return RangeParse::Unsatisfiable;
        }
        let end = if end_s.is_empty() {
            total - 1
        } else {
            let Ok(parsed_end) = end_s.parse::<u64>() else {
                return RangeParse::Ignore;
            };
            parsed_end.min(total - 1)
        };
        if start <= end {
            RangeParse::Valid(start, end)
        } else {
            RangeParse::Unsatisfiable
        }
    }
}

async fn collect_body_bounded(
    mut body: Box<dyn ContentBody>,
    max_bytes: u64,
) -> Result<Vec<u8>, ()> {
    let cap = usize::try_from(max_bytes).unwrap_or(0).min(4 * 1024 * 1024);
    let mut out = Vec::with_capacity(cap);
    while (out.len() as u64) < max_bytes {
        let want = usize::try_from(max_bytes - out.len() as u64).unwrap_or(usize::MAX);
        match body.next(want).await {
            Ok(Some(chunk)) => out.extend_from_slice(&chunk),
            Ok(None) => break,
            Err(_) => return Err(()),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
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
        assert!((2..=MAX_CONCURRENT_PREFETCH + MAX_CONCURRENT_DEMAND).contains(&p));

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
}

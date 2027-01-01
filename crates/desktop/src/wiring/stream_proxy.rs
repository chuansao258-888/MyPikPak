//! Local loopback multi-connection HTTP Range proxy for `libmpv` video playback.
//!
//! PikPak direct video links (`dl-*.mypikpak.com`) are often throttled per TCP
//! connection, while `libmpv`/FFmpeg opens only a single connection per stream.
//! This proxy listens on `127.0.0.1:0` with opaque per-stream tokens and serves
//! HTTP/1.1 `206 Partial Content` backed by a parallel 2 MiB sliding-window
//! chunk prefetcher over `ContentTransport` (reusing the app's pooled `reqwest`
//! client and proxy settings).

use mypikpak_core::retry::{
    PollFuture, RetryFuture, TokioSleeper, run_poller_with_state, run_retry,
};
use mypikpak_core::sync::lock;
use mypikpak_core::tasks::{PollSpec, PollTick, TaskScope};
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

use crate::limits::{
    STREAM_ACCEPT_ERROR_DELAY_MS, STREAM_ACCEPT_IMMEDIATE_DELAY_MS, STREAM_CHUNK_RETRY_POLICY,
    STREAM_CHUNK_SIZE, STREAM_MAX_CACHED_CHUNKS, STREAM_MAX_CONCURRENT_CONNECTIONS,
    STREAM_MAX_CONCURRENT_DEMAND, STREAM_MAX_CONCURRENT_PREFETCH, STREAM_MAX_HEADER_BYTES,
    STREAM_MAX_STREAMS, STREAM_PREFETCH_AHEAD,
};
use crate::platform::diag::{DiagEvent, LogLevel, log_event};
use mypikpak_core::playback::{StreamFailureLookup, UpstreamFailureClass};
use mypikpak_domain::http::{ErrorSignal, HttpClass, classify_http};
use mypikpak_domain::limits::{HTTP_REQUEST_TIMEOUT_MS, SLOW_OPERATION_TIMEOUT_MS};

const HEADER_READ_TIMEOUT: Duration = Duration::from_millis(HTTP_REQUEST_TIMEOUT_MS);
const SOCKET_WRITE_TIMEOUT: Duration = Duration::from_millis(SLOW_OPERATION_TIMEOUT_MS);

type StreamTable = Arc<Mutex<VecDeque<(String, Arc<StreamEntry>)>>>;

pub struct StreamProxy {
    port: u16,
    content: Arc<dyn ContentTransport>,
    streams: StreamTable,
    alive: Arc<AtomicBool>,
    shutdown: Arc<Notify>,
    runtime: tokio::runtime::Handle,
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
            runtime: handle.clone(),
        });
        let port_text = port.to_string();
        log_event(
            LogLevel::Info,
            "stream_proxy",
            &DiagEvent {
                op: "stream_proxy.start",
                code: "ok",
                elapsed_ms: None,
                fields: &[("port", &port_text)],
            },
        );
        crate::wiring::registry().spawn_on(
            &handle,
            "stream_proxy.accept_loop",
            TaskScope::Global,
            accept_loop(listener, streams, alive, shutdown, handle.clone()),
        );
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
    /// playback URL (`http://127.0.0.1:<port>/s/<token>`) plus its stream id.
    /// Reuses an existing entry when the upstream URL is identical.
    pub fn register(&self, upstream: SecretText) -> Option<RegisteredStream> {
        if !self.alive.load(Ordering::SeqCst) {
            return None;
        }
        let mut guard = lock(&self.streams);
        if let Some((token, _)) = guard
            .iter()
            .find(|(_, entry)| !entry.background && entry.upstream.expose() == upstream.expose())
        {
            return Some(RegisteredStream {
                url: format!("http://127.0.0.1:{}/s/{token}", self.port),
                stream_id: token.clone(),
            });
        }
        let token = crate::platform::token::confirmation_token()?;
        while guard.iter().filter(|(_, entry)| !entry.background).count() >= STREAM_MAX_STREAMS {
            let pos = guard.iter().position(|(_, entry)| {
                !entry.background && entry.active_conns.load(Ordering::Relaxed) == 0
            })?;
            if let Some((_, evicted)) = guard.remove(pos) {
                evicted.abort_all_in_flight();
            }
        }
        let entry = Arc::new(StreamEntry::new(
            upstream,
            Arc::clone(&self.content),
            STREAM_CHUNK_SIZE,
            self.runtime.clone(),
            false,
        ));
        guard.push_back((token.clone(), entry));
        Some(RegisteredStream {
            url: format!("http://127.0.0.1:{}/s/{token}", self.port),
            stream_id: token,
        })
    }

    /// Registers the single independent sound stream until its handle is dropped.
    pub fn register_background(&self, upstream: SecretText) -> Option<BackgroundStream> {
        if !self.alive.load(Ordering::SeqCst) {
            return None;
        }
        let mut guard = lock(&self.streams);
        if guard.iter().any(|(_, entry)| entry.background) {
            return None;
        }
        let token = crate::platform::token::confirmation_token()?;
        let entry = Arc::new(StreamEntry::new(
            upstream,
            Arc::clone(&self.content),
            STREAM_CHUNK_SIZE,
            self.runtime.clone(),
            true,
        ));
        guard.push_back((token.clone(), entry));
        Some(BackgroundStream {
            url: format!("http://127.0.0.1:{}/s/{token}", self.port),
            stream_id: token,
            streams: Arc::clone(&self.streams),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(content: Arc<dyn ContentTransport>) -> Arc<Self> {
        Arc::new(Self {
            port: 1,
            content,
            streams: Arc::new(Mutex::new(VecDeque::new())),
            alive: Arc::new(AtomicBool::new(true)),
            shutdown: Arc::new(Notify::new()),
            runtime: tokio::runtime::Handle::current(),
        })
    }
}

/// Owns the separate background slot.
pub struct BackgroundStream {
    pub url: String,
    stream_id: String,
    streams: StreamTable,
}

impl BackgroundStream {
    /// Identifies the stream for failure classification.
    pub fn stream_id(&self) -> &str {
        &self.stream_id
    }
}

impl Drop for BackgroundStream {
    fn drop(&mut self) {
        let mut streams = lock(&self.streams);
        if let Some(pos) = streams
            .iter()
            .position(|(token, entry)| entry.background && token == &self.stream_id)
            && let Some((_, entry)) = streams.remove(pos)
        {
            entry.abort_all_in_flight();
        }
    }
}

/// FB-12: the loopback URL of one registered stream and the id the mpv
/// controller keeps per playback generation for failure classification.
#[derive(Clone, Debug)]
pub struct RegisteredStream {
    pub url: String,
    pub stream_id: String,
}

impl StreamFailureLookup for StreamProxy {
    fn record_stream_failure(&self, stream_id: &str, class: UpstreamFailureClass) {
        let guard = lock(&self.streams);
        if let Some((_, entry)) = guard.iter().find(|(token, _)| token == stream_id) {
            entry.record_failure(class);
        }
    }

    fn last_stream_failure(&self, stream_id: &str) -> Option<UpstreamFailureClass> {
        let guard = lock(&self.streams);
        guard
            .iter()
            .find(|(token, _)| token == stream_id)
            .and_then(|(_, entry)| entry.last_failure())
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
        *lock(&self.abort) = Some(handle);
    }

    fn abort(&self) {
        if let Some(handle) = lock(&self.abort).take() {
            handle.abort();
        }
        self.finish(Err(()));
    }

    fn finish(&self, outcome: Result<Arc<[u8]>, ()>) {
        let mut slot = lock(&self.result);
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
            if let Some(outcome) = lock(&self.result).clone() {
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
            let mut cache = lock(&self.entry.cache);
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
    background: bool,
    prefetch_ahead: u64,
    chunk_size: u64,
    total_size: Mutex<Option<u64>>,
    last_failure: Mutex<Option<UpstreamFailureClass>>,
    probe_lock: tokio::sync::Mutex<()>,
    cache: Mutex<ChunkCache>,
    access_seq: AtomicU64,
    active_conns: AtomicUsize,
    prefetch_sem: Arc<Semaphore>,
    demand_sem: Arc<Semaphore>,
    runtime: tokio::runtime::Handle,
}

impl StreamEntry {
    fn new(
        upstream: SecretText,
        content: Arc<dyn ContentTransport>,
        chunk_size: u64,
        runtime: tokio::runtime::Handle,
        background: bool,
    ) -> Self {
        Self {
            upstream,
            content,
            background,
            prefetch_ahead: if background { 1 } else { STREAM_PREFETCH_AHEAD },
            chunk_size,
            total_size: Mutex::new(None),
            last_failure: Mutex::new(None),
            probe_lock: tokio::sync::Mutex::new(()),
            cache: Mutex::new(ChunkCache::default()),
            access_seq: AtomicU64::new(1),
            active_conns: AtomicUsize::new(0),
            prefetch_sem: Arc::new(Semaphore::new(if background {
                1
            } else {
                STREAM_MAX_CONCURRENT_PREFETCH
            })),
            demand_sem: Arc::new(Semaphore::new(if background {
                1
            } else {
                STREAM_MAX_CONCURRENT_DEMAND
            })),
            runtime,
        }
    }

    fn known_total_size(&self) -> Option<u64> {
        *lock(&self.total_size)
    }

    fn record_failure(&self, class: UpstreamFailureClass) {
        *lock(&self.last_failure) = Some(class);
    }

    fn clear_failure(&self) {
        *lock(&self.last_failure) = None;
    }

    fn last_failure(&self) -> Option<UpstreamFailureClass> {
        *lock(&self.last_failure)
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
        let _permit = if self.background {
            Some(self.demand_sem.acquire().await.map_err(|_| ())?)
        } else {
            None
        };
        let response = match self.content.get_range(&self.upstream, 0, 1).await {
            Ok(response) => response,
            Err(_) => {
                self.record_failure(UpstreamFailureClass::NetworkFailed);
                return Err(());
            }
        };
        if !matches!(
            classify_http(
                &ErrorSignal {
                    status: response.status,
                    ..ErrorSignal::default()
                },
                false
            ),
            HttpClass::PartialContent
        ) {
            self.record_failure(classify_stream_status(response.status));
            let status = response.status.to_string();
            log_event(
                LogLevel::Warn,
                "stream_proxy",
                &DiagEvent {
                    op: "stream_proxy.probe",
                    code: "rejected",
                    elapsed_ms: None,
                    fields: &[("status", &status)],
                },
            );
            return Err(());
        }
        let Some(total) = parse_content_range_total(response.content_range.as_deref()) else {
            self.record_failure(UpstreamFailureClass::NetworkFailed);
            return Err(());
        };
        self.clear_failure();
        *lock(&self.total_size) = Some(total);
        let host = redacted_host(self.upstream.expose());
        let total_text = total.to_string();
        let chunks = total.div_ceil(self.chunk_size).to_string();
        log_event(
            LogLevel::Info,
            "stream_proxy",
            &DiagEvent {
                op: "stream_proxy.probe",
                code: "ready",
                elapsed_ms: None,
                fields: &[
                    ("host", &host),
                    ("total_bytes", &total_text),
                    ("chunks", &chunks),
                ],
            },
        );
        Ok(total)
    }

    fn insert_ready_locked(&self, cache: &mut ChunkCache, idx: u64, bytes: Arc<[u8]>) {
        while cache.ready.len() >= STREAM_MAX_CACHED_CHUNKS && !cache.ready.contains_key(&idx) {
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
            let mut cache = lock(&self.cache);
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
            let mut cache = lock(&self.cache);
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
        let mut cache = lock(&self.cache);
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
        let join = crate::wiring::registry().spawn_on(
            &self.runtime,
            "stream_proxy.chunk_fetch",
            TaskScope::Global,
            async move {
                let mut guard = FlightGuard {
                    entry: Arc::clone(&entry),
                    idx,
                    flight: Arc::clone(&flight_task),
                    finished: false,
                };
                let outcome = entry.fetch_chunk_with_retry(offset, len, is_prefetch).await;
                {
                    let mut cache = lock(&entry.cache);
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
            },
        );
        flight.set_abort(join.abort_handle());
        Some(flight)
    }

    async fn fetch_chunk_with_retry(
        self: &Arc<Self>,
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
        let entry = Arc::clone(self);
        let mut attempt: u32 = 0;
        let result: Result<Arc<[u8]>, ChunkFailure> = run_retry(
            &STREAM_CHUNK_RETRY_POLICY,
            false,
            &TokioSleeper,
            &mut attempt,
            |attempt: &mut u32| Self::chunk_attempt(Arc::clone(&entry), offset, len, attempt),
            |failure: &ChunkFailure| match failure.class {
                UpstreamFailureClass::NetworkFailed => HttpClass::Retryable {
                    retry_after_ms: None,
                },
                UpstreamFailureClass::AuthExpired => HttpClass::AuthExpired,
            },
        )
        .await;
        match &result {
            Ok(_) => self.clear_failure(),
            Err(failure) => self.record_failure(failure.class),
        }
        result.map_err(|_| ())
    }

    // reuse-ignore: retry-attempt closure returning a future with its own chunk log fields; not the IPC diag record helper
    fn chunk_attempt<'a>(
        entry: Arc<Self>,
        offset: u64,
        len: u64,
        attempt: &'a mut u32,
    ) -> RetryFuture<'a, Arc<[u8]>, ChunkFailure> {
        let index = *attempt;
        Box::pin(async move {
            match entry.fetch_chunk_once(offset, len).await {
                Ok(bytes) => Ok(Arc::from(bytes)),
                Err(failure) => {
                    let offset_text = offset.to_string();
                    let len_text = len.to_string();
                    let attempt_text = index.to_string();
                    log_event(
                        LogLevel::Warn,
                        "stream_proxy",
                        &DiagEvent {
                            op: "stream_proxy.chunk",
                            code: "error",
                            elapsed_ms: None,
                            fields: &[
                                ("offset", &offset_text),
                                ("len", &len_text),
                                ("attempt", &attempt_text),
                                ("reason", failure.reason),
                            ],
                        },
                    );
                    *attempt = attempt.saturating_add(1);
                    Err(failure)
                }
            }
        })
    }

    async fn fetch_chunk_once(&self, offset: u64, len: u64) -> Result<Vec<u8>, ChunkFailure> {
        let response = self
            .content
            .get_range(&self.upstream, offset, len)
            .await
            .map_err(|_| ChunkFailure::network("transport"))?;
        if !matches!(
            classify_http(
                &ErrorSignal {
                    status: response.status,
                    ..ErrorSignal::default()
                },
                false
            ),
            HttpClass::PartialContent
        ) {
            return Err(ChunkFailure {
                reason: "non_206_status",
                class: classify_stream_status(response.status),
            });
        }
        if parse_content_range_start(response.content_range.as_deref()) != Some(offset) {
            return Err(ChunkFailure::network("range_start_mismatch"));
        }
        let bytes = collect_body_bounded(response.body, len)
            .await
            .map_err(|_| ChunkFailure::network("body_read"))?;
        if bytes.len() as u64 != len {
            return Err(ChunkFailure::network("short_body"));
        }
        Ok(bytes)
    }

    async fn get_chunk(self: &Arc<Self>, idx: u64, total_size: u64) -> Result<Arc<[u8]>, ()> {
        for _ in 0..3 {
            {
                let mut cache = lock(&self.cache);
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

struct AcceptState {
    listener: TcpListener,
    streams: StreamTable,
    shutdown: Arc<Notify>,
    runtime: tokio::runtime::Handle,
    conn_sem: Arc<Semaphore>,
    alive: Arc<AtomicBool>,
}

async fn accept_loop(
    listener: TcpListener,
    streams: StreamTable,
    alive: Arc<AtomicBool>,
    shutdown: Arc<Notify>,
    runtime: tokio::runtime::Handle,
) {
    let stop_alive = Arc::clone(&alive);
    let spec = PollSpec::new(STREAM_ACCEPT_IMMEDIATE_DELAY_MS)
        .with_stop(move || !stop_alive.load(Ordering::SeqCst))
        .with_next_delay(|state| {
            Some(if state.idle_ticks > 0 {
                STREAM_ACCEPT_ERROR_DELAY_MS
            } else {
                STREAM_ACCEPT_IMMEDIATE_DELAY_MS
            })
        });
    let mut accept = AcceptState {
        listener,
        streams,
        shutdown,
        runtime,
        conn_sem: Arc::new(Semaphore::new(STREAM_MAX_CONCURRENT_CONNECTIONS)),
        alive,
    };
    let _ = run_poller_with_state(&mut accept, spec, |accept, _poll| -> PollFuture<'_> {
        Box::pin(async move {
            let accepted = {
                let shutdown = &accept.shutdown;
                let listener = &accept.listener;
                tokio::select! {
                    biased;
                    _ = shutdown.notified() => return PollTick::Stop,
                    res = listener.accept() => res,
                }
            };
            let (socket, _) = match accepted {
                Ok(pair) => pair,
                Err(err) => {
                    let err = err.to_string();
                    log_event(
                        LogLevel::Warn,
                        "stream_proxy",
                        &DiagEvent {
                            op: "stream_proxy.accept",
                            code: "error",
                            elapsed_ms: None,
                            fields: &[("err", &err)],
                        },
                    );
                    return PollTick::Idle;
                }
            };
            let _ = socket.set_nodelay(true);
            let Ok(permit) = Arc::clone(&accept.conn_sem).try_acquire_owned() else {
                drop(socket);
                return PollTick::Active;
            };
            let streams = Arc::clone(&accept.streams);
            crate::wiring::registry().spawn_on(
                &accept.runtime,
                "stream_proxy.connection",
                TaskScope::Global,
                async move {
                    let _permit = permit;
                    let _ = handle_connection(socket, streams).await;
                },
            );
            PollTick::Active
        })
    })
    .await;
    accept.alive.store(false, Ordering::SeqCst);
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
            if buf.len() > STREAM_MAX_HEADER_BYTES {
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
        let guard = lock(&streams);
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
    entry.abort_stale_prefetches(initial_chunk, initial_chunk + entry.prefetch_ahead);

    let mut pos = start;
    while pos <= end {
        let chunk_idx = pos / entry.chunk_size;
        // Start demand chunk first (uses dedicated demand_sem), then arm background prefetches.
        let _ = entry.ensure_chunk_started(chunk_idx, total_size, false);
        for ahead in 1..=entry.prefetch_ahead {
            let target = chunk_idx + ahead;
            if target < total_chunks {
                let _ = entry.ensure_chunk_started(target, total_size, true);
            }
        }
        let Ok(chunk) = entry.get_chunk(chunk_idx, total_size).await else {
            let chunk_idx_text = chunk_idx.to_string();
            let pos_text = pos.to_string();
            let end_text = end.to_string();
            log_event(
                LogLevel::Warn,
                "stream_proxy",
                &DiagEvent {
                    op: "stream_proxy.serve",
                    code: "aborted",
                    elapsed_ms: None,
                    fields: &[
                        ("reason", "chunk_failed"),
                        ("chunk_idx", &chunk_idx_text),
                        ("pos", &pos_text),
                        ("end", &end_text),
                    ],
                },
            );
            break;
        };
        let chunk_offset = (pos % entry.chunk_size) as usize;
        if chunk_offset >= chunk.len() {
            entry.record_failure(UpstreamFailureClass::NetworkFailed);
            let chunk_idx_text = chunk_idx.to_string();
            let pos_text = pos.to_string();
            let end_text = end.to_string();
            log_event(
                LogLevel::Warn,
                "stream_proxy",
                &DiagEvent {
                    op: "stream_proxy.serve",
                    code: "aborted",
                    elapsed_ms: None,
                    fields: &[
                        ("reason", "short_chunk"),
                        ("chunk_idx", &chunk_idx_text),
                        ("pos", &pos_text),
                        ("end", &end_text),
                    ],
                },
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

/// FB-12: one failed chunk attempt with its classification.
#[derive(Clone, Copy, Debug)]
struct ChunkFailure {
    reason: &'static str,
    class: UpstreamFailureClass,
}

impl ChunkFailure {
    fn network(reason: &'static str) -> Self {
        Self {
            reason,
            class: UpstreamFailureClass::NetworkFailed,
        }
    }
}

/// FB-12: CDN status classification through `domain::http::classify_http`
/// (BE-R1). `classify_http` maps 410 Gone into the 4xx `InvalidInput` class,
/// so every 4xx refusal (auth/forbidden/not-found/gone) is an expired link;
/// 5xx, 429, 408 and transport/short-body failures are transient network.
fn classify_stream_status(status: u16) -> UpstreamFailureClass {
    match classify_http(
        &ErrorSignal {
            status,
            ..ErrorSignal::default()
        },
        false,
    ) {
        HttpClass::AuthExpired
        | HttpClass::PermissionDenied
        | HttpClass::NotFound
        | HttpClass::RangeNotSatisfiable
        | HttpClass::InvalidInput => UpstreamFailureClass::AuthExpired,
        _ => UpstreamFailureClass::NetworkFailed,
    }
}

#[cfg(test)]
#[path = "stream_proxy_tests.rs"]
mod tests;

#[cfg(test)]
mod background_tests {
    use super::*;
    use mypikpak_provider_pikpak::ContentFuture;

    struct NoContent;
    impl ContentTransport for NoContent {
        fn get_range<'a>(&'a self, _: &'a SecretText, _: u64, _: u64) -> ContentFuture<'a> {
            Box::pin(std::future::pending())
        }
    }

    fn proxy() -> StreamProxy {
        StreamProxy {
            port: 1,
            content: Arc::new(NoContent),
            streams: Arc::new(Mutex::new(VecDeque::new())),
            alive: Arc::new(AtomicBool::new(true)),
            shutdown: Arc::new(Notify::new()),
            runtime: tokio::runtime::Handle::current(),
        }
    }

    #[tokio::test]
    async fn sai_r9_a_background_stream_never_takes_a_place_of_the_player() {
        let proxy = proxy();
        let players: Vec<_> = (0..STREAM_MAX_STREAMS)
            .map(|n| {
                proxy
                    .register(SecretText::new(format!("player-{n}")))
                    .unwrap()
            })
            .collect();
        let sound = proxy.register_background(SecretText::new("sound")).unwrap();
        {
            let streams = lock(&proxy.streams);
            assert_eq!(streams.len(), STREAM_MAX_STREAMS + 1);
            assert!(
                players
                    .iter()
                    .all(|player| streams.iter().any(|(id, _)| id == &player.stream_id))
            );
            let entry = &streams
                .iter()
                .find(|(id, _)| id == &sound.stream_id)
                .unwrap()
                .1;
            assert_eq!(entry.prefetch_ahead, 1);
            assert_eq!(entry.prefetch_sem.available_permits(), 1);
            assert_eq!(entry.demand_sem.available_permits(), 1);
        }
        proxy.register(SecretText::new("another-player")).unwrap();
        assert!(
            lock(&proxy.streams)
                .iter()
                .any(|(id, _)| id == &sound.stream_id)
        );
    }

    #[tokio::test]
    async fn sai_r9_a_background_stream_gives_its_place_back() {
        let proxy = proxy();
        let first = proxy.register_background(SecretText::new("first")).unwrap();
        assert!(
            proxy
                .register_background(SecretText::new("second"))
                .is_none()
        );
        let id = first.stream_id.clone();
        drop(first);
        assert!(!lock(&proxy.streams).iter().any(|(token, _)| token == &id));
        assert!(
            proxy
                .register_background(SecretText::new("second"))
                .is_some()
        );
    }

    struct EmptyBody;
    impl ContentBody for EmptyBody {
        fn next<'a>(
            &'a mut self,
            _max_len: usize,
        ) -> mypikpak_provider_pikpak::ContentBodyFuture<'a> {
            Box::pin(async { Ok(None) })
        }
    }

    struct ProbeContent;
    impl ContentTransport for ProbeContent {
        fn get_range<'a>(&'a self, _: &'a SecretText, _: u64, _: u64) -> ContentFuture<'a> {
            Box::pin(async {
                Ok(mypikpak_provider_pikpak::ContentResponse {
                    status: 206,
                    content_range: Some("bytes 0-0/100".into()),
                    content_length: Some(1),
                    body: Box::new(EmptyBody),
                })
            })
        }
    }

    #[tokio::test]
    async fn sai_r9_the_size_probe_of_the_player_waits_for_nobody() {
        let player = Arc::new(StreamEntry::new(
            SecretText::new("player"),
            Arc::new(ProbeContent),
            STREAM_CHUNK_SIZE,
            tokio::runtime::Handle::current(),
            false,
        ));
        let _player_permits = player
            .demand_sem
            .acquire_many(STREAM_MAX_CONCURRENT_DEMAND as u32)
            .await
            .unwrap();
        assert_eq!(player.demand_sem.available_permits(), 0);
        assert_eq!(player.ensure_total_size().await, Ok(100));

        let background = Arc::new(StreamEntry::new(
            SecretText::new("sound"),
            Arc::new(ProbeContent),
            STREAM_CHUNK_SIZE,
            tokio::runtime::Handle::current(),
            true,
        ));
        let permit = background.demand_sem.acquire().await.unwrap();
        let fut = background.ensure_total_size();
        tokio::pin!(fut);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(std::future::Future::poll(fut.as_mut(), &mut cx).is_pending());
        drop(permit);
        assert_eq!(fut.await, Ok(100));
    }
}

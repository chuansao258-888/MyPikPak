//! P-6b media-content test infrastructure: scripted content plane serving
//! real image bytes, keyed transports and the adapter harness (L-07).
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use mypikpak_core::playback::ports::{
    IMAGE_MAX_BYTES, MediaBytes, MediaContent, THUMB_MAX_BYTES, TextBytes,
};
use mypikpak_domain::{drive::EntryId, error::DomainError};
use mypikpak_provider_pikpak::PikPakMediaContent;
use mypikpak_provider_pikpak::transport::{
    ApiRequest, ApiResponse, ApiTransport, ContentBody, ContentBodyFuture, ContentFuture,
    ContentResponse, ContentTransport, SecretText, TransportError, TransportFuture,
};
use serde_json::{Value, json};
use tokio::sync::Barrier;

use crate::common::{Clock, Fake, clocked};
use crate::tcommon::{ContentCall, drv04_file};

pub const THUMB_URL: &str = "https://thumb.example/t?sig=THUMB-SECRET";
pub const MIRROR_URL: &str = "https://mirror.example/q?token=OCTET-MIRROR";
/// Every synthetic link carries one of these markers, so a rendered marker
/// proves a signed link leaked (PV-12).
pub const LINK_MARKERS: &[&str] = &[
    "OCTET-SECRET",
    "WEB-SIG",
    "MEDIA-SECRET",
    "THUMB-SECRET",
    "OCTET-MIRROR",
];

pub const IMAGE_BUDGET: u64 = IMAGE_MAX_BYTES as u64;
pub const THUMB_BUDGET: u64 = THUMB_MAX_BYTES as u64;
/// The size `image_body` declares for its synthetic entry (PV-40: a 206 must
/// then answer exactly this many bytes).
pub const ENTRY_SIZE: u64 = 4096;

pub fn entry(id: &str) -> EntryId {
    EntryId(id.to_owned())
}

pub fn account() -> String {
    "acct".to_owned()
}

// Image payloads (magic + deterministic tail)

fn with_head(head: &[u8]) -> Vec<u8> {
    let mut body = head.to_vec();
    body.extend(1u8..=24);
    body
}

pub fn png_body() -> Vec<u8> {
    with_head(b"\x89PNG\r\n\x1a\n")
}
pub fn jpeg_body() -> Vec<u8> {
    with_head(&[0xFF, 0xD8, 0xFF, 0xE0])
}
pub fn webp_body() -> Vec<u8> {
    with_head(b"RIFF\x18\x00\x00\x00WEBP")
}
pub fn gif_body() -> Vec<u8> {
    with_head(b"GIF89a")
}
pub fn bmp_body() -> Vec<u8> {
    with_head(b"BM")
}
pub fn junk_body() -> Vec<u8> {
    b"this is not an image header".to_vec()
}

// Content plane

const FILLER: u8 = 0x2A;

/// One scripted content-plane answer. `payload` is served verbatim; `filler`
/// adds synthetic bytes behind it, so an over-budget body never has to be
/// materialized in the fixture.
#[derive(Clone)]
pub struct MediaScript {
    pub status: u16,
    pub content_range: Option<String>,
    pub content_length: Option<u64>,
    pub payload: Vec<u8>,
    pub filler: u64,
    /// The answer itself fails: no connection was established.
    pub transport_error: bool,
    /// Bytes per pull, so a mid-stream loss can be scripted.
    pub chunk: Option<usize>,
    /// After this many served bytes every further answer is an error.
    pub fail_after: Option<u64>,
    /// Bytes more than requested in every pull: a host that overshoots the
    /// adapter's `max` (PV-40).
    pub oversize: usize,
}

fn scripted(status: u16) -> MediaScript {
    MediaScript {
        status,
        content_range: None,
        content_length: None,
        payload: Vec::new(),
        filler: 0,
        transport_error: false,
        chunk: None,
        fail_after: None,
        oversize: 0,
    }
}

/// 206 whose `Content-Range` covers exactly `payload`.
pub fn served(payload: &[u8]) -> MediaScript {
    ranged(
        &format!("bytes 0-{}/{}", payload.len() - 1, payload.len()),
        payload,
        0,
    )
}

/// 206 answering the whole object at `total`: window and total agree and the
/// body really carries that many bytes, magic first (PV-40 consistent pair).
pub fn served_at(total: u64, payload: &[u8]) -> MediaScript {
    let range = format!("bytes 0-{}/{total}", total - 1);
    ranged(&range, payload, total - payload.len() as u64)
}

/// 206 delivering exactly the size `image_body` declares.
pub fn served_full(payload: &[u8]) -> MediaScript {
    served_at(ENTRY_SIZE, payload)
}

/// 200 whole-body with neither Content-Length nor Content-Range (chunked), as
/// the live thumbnail server answers (P02 phase-2).
pub fn served_chunked(payload: &[u8]) -> MediaScript {
    MediaScript {
        payload: payload.to_vec(),
        ..scripted(200)
    }
}

/// A host that serves more bytes per pull than the adapter asked for.
pub fn oversize(range: &str, payload: &[u8], filler: u64, extra: usize) -> MediaScript {
    MediaScript {
        oversize: extra,
        ..ranged(range, payload, filler)
    }
}

pub fn ranged(range: &str, payload: &[u8], filler: u64) -> MediaScript {
    MediaScript {
        content_range: Some(range.to_owned()),
        payload: payload.to_vec(),
        filler,
        ..scripted(206)
    }
}

/// 206 serving at most `chunk` bytes per pull and dying after `fail_after`.
pub fn dying_at(range: &str, payload: &[u8], chunk: usize, fail_after: u64) -> MediaScript {
    MediaScript {
        filler: fail_after + 4 * 1024,
        chunk: Some(chunk),
        fail_after: Some(fail_after),
        ..ranged(range, payload, 0)
    }
}

/// 200 whole-body answer.
pub fn full(content_length: Option<u64>, payload: &[u8], filler: u64) -> MediaScript {
    MediaScript {
        content_length,
        payload: payload.to_vec(),
        filler,
        ..scripted(200)
    }
}

pub fn status(code: u16) -> MediaScript {
    scripted(code)
}

pub fn connection_failed() -> MediaScript {
    MediaScript {
        transport_error: true,
        ..scripted(206)
    }
}

struct MediaBody {
    payload: Vec<u8>,
    total: u64,
    cursor: u64,
    chunk: Option<usize>,
    fail_after: Option<u64>,
    oversize: usize,
    pulled: Arc<AtomicU64>,
}

impl ContentBody for MediaBody {
    fn next<'a>(&'a mut self, max_len: usize) -> ContentBodyFuture<'a> {
        Box::pin(async move {
            let pulled = self.pulled.load(Ordering::Relaxed);
            if self.fail_after.is_some_and(|after| pulled >= after) {
                return Err(TransportError);
            }
            if self.cursor >= self.total {
                return Ok(None);
            }
            let ask = self
                .chunk
                .map_or(max_len as u64, |chunk| (chunk as u64).min(max_len as u64))
                + self.oversize as u64;
            let take = ask.min(self.total - self.cursor) as usize;
            let start = self.cursor as usize;
            let head = self.payload.len().min(start + take);
            let mut chunk = Vec::with_capacity(take);
            if head > start {
                chunk.extend_from_slice(&self.payload[start..head]);
            }
            chunk.resize(take, FILLER);
            self.cursor += take as u64;
            self.pulled.fetch_add(take as u64, Ordering::Relaxed);
            Ok(Some(chunk.into()))
        })
    }
}

#[derive(Default)]
struct MediaState {
    calls: Mutex<Vec<ContentCall>>,
    queue: Mutex<VecDeque<MediaScript>>,
    keyed: Mutex<HashMap<String, MediaScript>>,
    pulled: Arc<AtomicU64>,
}

#[derive(Clone, Default)]
pub struct MediaFake {
    state: Arc<MediaState>,
    /// When set, every answer waits until all reads are in flight.
    gate: Option<Arc<Barrier>>,
}

impl MediaFake {
    pub fn scripts(items: Vec<MediaScript>) -> Self {
        Self {
            state: Arc::new(MediaState {
                queue: Mutex::new(items.into()),
                ..MediaState::default()
            }),
            gate: None,
        }
    }

    /// Answers selected by the requested link, so two concurrent reads cannot
    /// be confused by script order.
    pub fn keyed(items: Vec<(&str, MediaScript)>) -> Self {
        Self {
            state: Arc::new(MediaState {
                keyed: Mutex::new(
                    items
                        .into_iter()
                        .map(|(url, script)| (url.to_owned(), script))
                        .collect(),
                ),
                ..MediaState::default()
            }),
            gate: None,
        }
    }

    /// Both reads must be in flight at once; a serialized adapter blocks here
    /// and the test timeout reports it.
    pub fn gated(mut self, limit: usize) -> Self {
        self.gate = Some(Arc::new(Barrier::new(limit)));
        self
    }

    pub fn calls(&self) -> Vec<ContentCall> {
        self.state.calls.lock().unwrap().clone()
    }

    pub fn urls(&self) -> Vec<String> {
        self.calls().into_iter().map(|call| call.url).collect()
    }

    /// Total body bytes the adapter actually drew (laziness and
    /// stop-immediately are measured through this).
    pub fn pulled(&self) -> u64 {
        self.state.pulled.load(Ordering::Relaxed)
    }
}

impl ContentTransport for MediaFake {
    fn get_range<'a>(
        &'a self,
        url: &'a SecretText,
        offset: u64,
        max_len: u64,
    ) -> ContentFuture<'a> {
        self.state.calls.lock().unwrap().push(ContentCall {
            url: url.expose().to_owned(),
            offset,
            max_len,
        });
        let script = match self.state.keyed.lock().unwrap().remove(url.expose()) {
            Some(script) => script,
            None => self
                .state
                .queue
                .lock()
                .unwrap()
                .pop_front()
                .expect("media content fake scripted to exhaustion"),
        };
        let pulled = Arc::clone(&self.state.pulled);
        let gate = self.gate.clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.wait().await;
            }
            if script.transport_error {
                return Err(TransportError);
            }
            let total = script.payload.len() as u64 + script.filler;
            Ok(ContentResponse {
                status: script.status,
                content_range: script.content_range,
                content_length: script.content_length,
                body: Box::new(MediaBody {
                    payload: script.payload,
                    total,
                    cursor: 0,
                    chunk: script.chunk,
                    fail_after: script.fail_after,
                    oversize: script.oversize,
                    pulled,
                }),
            })
        })
    }
}

// API plane

/// Scripted DRV-04 answers selected by the requested id segment.
#[derive(Clone, Default)]
pub struct KeyedApi(Arc<KeyedState>);

#[derive(Default)]
struct KeyedState {
    bodies: HashMap<String, Value>,
    requests: Mutex<Vec<ApiRequest>>,
}

impl KeyedApi {
    pub fn make(bodies: Vec<(&str, Value)>) -> Self {
        Self(Arc::new(KeyedState {
            bodies: bodies
                .into_iter()
                .map(|(id, body)| (id.to_owned(), body))
                .collect(),
            requests: Mutex::new(Vec::new()),
        }))
    }

    pub fn requests(&self) -> Vec<ApiRequest> {
        self.0.requests.lock().unwrap().clone()
    }
}

impl ApiTransport for KeyedApi {
    fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a> {
        let id = request.segments.last().cloned().unwrap_or_default();
        let body = self
            .0
            .bodies
            .get(&id)
            .expect("keyed api fake has no body for this entry id")
            .clone();
        self.0.requests.lock().unwrap().push(request);
        Box::pin(async move { Ok(ApiResponse { status: 200, body }) })
    }
}

// Fixtures and harness

/// DRV-04 `usage=ALL` body of an image entry (TRN-01 keys, synthetic values).
pub fn image_body(id: &str, mutation: impl FnOnce(&mut Value)) -> Value {
    drv04_file(|body| {
        body["id"] = json!(id);
        body["name"] = json!("photo.png");
        body["mime_type"] = json!("image/png");
        body["size"] = json!(ENTRY_SIZE.to_string());
        mutation(body);
    })
}

/// DRV-04 plain-detail body carrying `thumbnail_link` (DRV-01 key list).
pub fn thumb_body(id: &str, mutation: impl FnOnce(&mut Value)) -> Value {
    image_body(id, |body| {
        body["thumbnail_link"] = json!(THUMB_URL);
        mutation(body);
    })
}

pub fn text_body(id: &str, name: &str, size: u64) -> Value {
    drv04_file(|body| {
        body["id"] = json!(id);
        body["name"] = json!(name);
        body["mime_type"] = json!("text/plain");
        body["size"] = json!(size.to_string());
    })
}

pub fn drop(body: &mut Value, key: &str) {
    body.as_object_mut().expect("synthetic body").remove(key);
}

pub type Media = PikPakMediaContent<Fake, MediaFake, Clock>;

pub fn harness(bodies: Vec<ApiResponse>, content: MediaFake) -> (Media, Fake, MediaFake) {
    let api = Fake::make(bodies.into_iter().map(Ok).collect());
    let (_delays, sleeper) = clocked();
    let adapter = PikPakMediaContent::with_sleeper(api.clone(), Arc::new(content.clone()), sleeper);
    (adapter, api, content)
}

pub type KeyedMedia = PikPakMediaContent<KeyedApi, MediaFake, Clock>;

/// Independent entries served by id and by link, for the concurrency proof.
pub fn keyed_media(
    entries: Vec<(&str, Value, &str, MediaScript)>,
    gate: usize,
) -> (KeyedMedia, KeyedApi, MediaFake) {
    let api = KeyedApi::make(
        entries
            .iter()
            .map(|(id, body, ..)| (*id, body.clone()))
            .collect(),
    );
    let content = MediaFake::keyed(
        entries
            .iter()
            .map(|(_, _, url, script)| (*url, script.clone()))
            .collect(),
    )
    .gated(gate);
    let (_delays, sleeper) = clocked();
    let adapter = PikPakMediaContent::with_sleeper(api.clone(), Arc::new(content.clone()), sleeper);
    (adapter, api, content)
}

pub async fn read_image(media: &dyn MediaContent, id: &str) -> Result<MediaBytes, DomainError> {
    crate::common::timed(media.image(&account(), &entry(id))).await
}

pub async fn read_thumbnail(media: &dyn MediaContent, id: &str) -> Result<MediaBytes, DomainError> {
    crate::common::timed(media.thumbnail(&account(), &entry(id))).await
}

pub async fn read_text(media: &dyn MediaContent, id: &str) -> Result<TextBytes, DomainError> {
    crate::common::timed(media.text(&account(), &entry(id))).await
}

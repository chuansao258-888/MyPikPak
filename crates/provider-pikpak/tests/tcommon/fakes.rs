#![allow(dead_code)]

use mypikpak_core::transfers::ports::{Clock as CoreClock, TransferFuture};
use mypikpak_provider_pikpak::{
    ContentBody, ContentBodyFuture, ContentFuture, ContentResponse, ContentTransport, HandleSource,
    ObjectCredentials, ObjectError, ObjectFuture, ObjectPart, ObjectStorage, SecretText,
    TransportError,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

// ---------------------------------------------------------------------------
// Content plane (PV-28 streaming)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct ContentCall {
    pub url: String,
    pub offset: u64,
    pub max_len: u64,
}

/// Shared pull counter of one scripted body: tests assert how many bytes
/// the adapter actually drew, proving laziness and drop-then-stop.
#[derive(Clone, Default)]
pub struct BodyPull(pub Arc<AtomicU64>);

impl BodyPull {
    pub fn pulled(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

struct ScriptedBody {
    remaining: u64,
    pulled: BodyPull,
    /// After this many pulled bytes the connection "dies": every
    /// further answer is `Err(TransportError)` and nothing is pulled.
    fail_after: Option<u64>,
}

impl ContentBody for ScriptedBody {
    fn next<'a>(&'a mut self, max_len: usize) -> ContentBodyFuture<'a> {
        Box::pin(async move {
            if let Some(fail_after) = self.fail_after
                && self.pulled.0.load(Ordering::Relaxed) >= fail_after
            {
                return Err(TransportError);
            }
            if self.remaining == 0 {
                return Ok(None);
            }
            let take = (max_len as u64).min(self.remaining) as usize;
            self.remaining -= take as u64;
            self.pulled.0.fetch_add(take as u64, Ordering::Relaxed);
            Ok(Some(super::harness::bytes(take).into()))
        })
    }
}

pub struct ContentScript {
    pub status: u16,
    pub content_range: Option<String>,
    pub content_length: Option<u64>,
    pub body_total: u64,
    pub fail_after: Option<u64>,
    pull: BodyPull,
}

impl ContentScript {
    pub fn pulled(&self) -> u64 {
        self.pull.pulled()
    }
    /// Handle to the pull counter that survives moving the script into
    /// the fake; the adapter's laziness is measured through it.
    pub fn pull_counter(&self) -> BodyPull {
        self.pull.clone()
    }
    pub fn ok(self) -> Result<ContentResponse, TransportError> {
        let total = self.body_total;
        let pull = self.pull.clone();
        Ok(ContentResponse {
            status: self.status,
            content_range: self.content_range,
            content_length: self.content_length,
            body: Box::new(ScriptedBody {
                remaining: total,
                pulled: pull,
                fail_after: self.fail_after,
            }),
        })
    }
}

pub fn content206(content_range: Option<&str>, body_total: u64) -> ContentScript {
    ContentScript {
        status: 206,
        content_range: content_range.map(str::to_owned),
        content_length: None,
        body_total,
        fail_after: None,
        pull: BodyPull::default(),
    }
}

/// PV5-08: a 206 whose connection dies after `fail_after` pulled
/// bytes; later answers are errors and pull nothing more.
pub fn content206_failing(
    content_range: Option<&str>,
    body_total: u64,
    fail_after: u64,
) -> ContentScript {
    ContentScript {
        fail_after: Some(fail_after),
        ..content206(content_range, body_total)
    }
}

pub fn content_status(status: u16) -> ContentScript {
    ContentScript {
        status,
        content_range: None,
        content_length: None,
        body_total: 0,
        fail_after: None,
        pull: BodyPull::default(),
    }
}

pub fn content200(content_length: Option<u64>, body_total: u64) -> ContentScript {
    ContentScript {
        status: 200,
        content_range: None,
        content_length,
        body_total,
        fail_after: None,
        pull: BodyPull::default(),
    }
}

#[derive(Default)]
struct ContentState {
    calls: Mutex<Vec<ContentCall>>,
    responses: Mutex<VecDeque<Result<ContentResponse, TransportError>>>,
}

#[derive(Clone, Default)]
pub struct ContentFake(Arc<ContentState>);

impl ContentFake {
    pub fn make(responses: Vec<Result<ContentResponse, TransportError>>) -> Self {
        Self(Arc::new(ContentState {
            calls: Mutex::new(Vec::new()),
            responses: Mutex::new(responses.into_iter().collect()),
        }))
    }
    pub fn scripts(items: Vec<ContentScript>) -> Self {
        Self::make(items.into_iter().map(ContentScript::ok).collect())
    }
    pub fn calls(&self) -> Vec<ContentCall> {
        self.0.calls.lock().unwrap().clone()
    }
}

impl ContentTransport for ContentFake {
    fn get_range<'a>(
        &'a self,
        url: &'a SecretText,
        offset: u64,
        max_len: u64,
    ) -> ContentFuture<'a> {
        self.0.calls.lock().unwrap().push(ContentCall {
            url: url.expose().to_owned(),
            offset,
            max_len,
        });
        let response = self
            .0
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .expect("content fake scripted to exhaustion");
        Box::pin(async move { response })
    }
}

// ---------------------------------------------------------------------------
// Object plane (PV-23)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum ObjectEvent {
    Put {
        bucket: String,
        len: usize,
    },
    Initiate {
        bucket: String,
    },
    Part {
        upload_id: String,
        part_number: u32,
        len: usize,
    },
    Complete {
        upload_id: String,
        parts: Vec<ObjectPart>,
    },
    Abort {
        upload_id: String,
    },
}

#[derive(Default)]
struct ObjectState {
    events: Mutex<Vec<ObjectEvent>>,
    put: Mutex<VecDeque<Result<(), ObjectError>>>,
    initiate: Mutex<VecDeque<Result<String, ObjectError>>>,
    part: Mutex<VecDeque<Result<String, ObjectError>>>,
    complete: Mutex<VecDeque<Result<(), ObjectError>>>,
    abort: Mutex<VecDeque<Result<(), ObjectError>>>,
}

#[derive(Clone, Default)]
pub struct ObjectFake(Arc<ObjectState>);

impl ObjectFake {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn events(&self) -> Vec<ObjectEvent> {
        self.0.events.lock().unwrap().clone()
    }
    pub fn fail_put(&self, error: ObjectError) {
        self.0.put.lock().unwrap().push_back(Err(error));
    }
    pub fn fail_initiate(&self, error: ObjectError) {
        self.0.initiate.lock().unwrap().push_back(Err(error));
    }
    pub fn fail_part(&self, error: ObjectError) {
        self.0.part.lock().unwrap().push_back(Err(error));
    }
    pub fn fail_complete(&self, error: ObjectError) {
        self.0.complete.lock().unwrap().push_back(Err(error));
    }
    pub fn fail_abort(&self, error: ObjectError) {
        self.0.abort.lock().unwrap().push_back(Err(error));
    }
    fn next<T>(queue: &mut VecDeque<T>, default: impl FnOnce() -> T) -> T {
        queue.pop_front().unwrap_or_else(default)
    }
}

impl ObjectStorage for ObjectFake {
    fn put<'a>(
        &'a self,
        credentials: &'a ObjectCredentials,
        body: bytes::Bytes,
    ) -> ObjectFuture<'a, ()> {
        let len = body.len();
        self.0.events.lock().unwrap().push(ObjectEvent::Put {
            bucket: credentials.bucket.clone(),
            len,
        });
        let response = ObjectFake::next(&mut self.0.put.lock().unwrap(), || Ok(()));
        Box::pin(async move { response })
    }

    fn initiate<'a>(&'a self, credentials: &'a ObjectCredentials) -> ObjectFuture<'a, String> {
        self.0.events.lock().unwrap().push(ObjectEvent::Initiate {
            bucket: credentials.bucket.clone(),
        });
        let response = ObjectFake::next(&mut self.0.initiate.lock().unwrap(), || {
            Ok("upload-id-1".to_owned())
        });
        Box::pin(async move { response })
    }

    fn put_part<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        upload_id: &'a str,
        part_number: u32,
        body: bytes::Bytes,
    ) -> ObjectFuture<'a, String> {
        let len = body.len();
        self.0.events.lock().unwrap().push(ObjectEvent::Part {
            upload_id: upload_id.to_owned(),
            part_number,
            len,
        });
        let etag = format!("etag-{part_number}");
        let response = ObjectFake::next(&mut self.0.part.lock().unwrap(), || Ok(etag));
        Box::pin(async move { response })
    }

    fn complete<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        upload_id: &'a str,
        parts: Vec<ObjectPart>,
    ) -> ObjectFuture<'a, ()> {
        self.0.events.lock().unwrap().push(ObjectEvent::Complete {
            upload_id: upload_id.to_owned(),
            parts,
        });
        let response = ObjectFake::next(&mut self.0.complete.lock().unwrap(), || Ok(()));
        Box::pin(async move { response })
    }

    fn abort<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        upload_id: &'a str,
    ) -> ObjectFuture<'a, ()> {
        self.0.events.lock().unwrap().push(ObjectEvent::Abort {
            upload_id: upload_id.to_owned(),
        });
        let response = ObjectFake::next(&mut self.0.abort.lock().unwrap(), || Ok(()));
        Box::pin(async move { response })
    }
}

// ---------------------------------------------------------------------------
// Clocks and handles
// ---------------------------------------------------------------------------

/// Core clock fake: `now_ms` and `unix_ms` are independent (PV-29).
pub struct FixedClock {
    pub now_ms: u64,
    pub unix_ms: u64,
}

impl FixedClock {
    pub fn new(ms: u64) -> Self {
        Self {
            now_ms: ms,
            unix_ms: ms,
        }
    }
    pub fn skewed(now_ms: u64, unix_ms: u64) -> Self {
        Self { now_ms, unix_ms }
    }
}

impl CoreClock for FixedClock {
    fn now_ms(&self) -> u64 {
        self.now_ms
    }
    fn unix_ms(&self) -> u64 {
        self.unix_ms
    }
    fn sleep_until<'a>(&'a self, _deadline_ms: u64) -> TransferFuture<'a, ()> {
        Box::pin(async { unreachable!("the download adapter never awaits the clock") })
    }
}

/// Deterministic random-handle source: `handle-0`, `handle-1`, …
pub fn counter_handles() -> (HandleSource, Arc<AtomicUsize>) {
    let counter = Arc::new(AtomicUsize::new(0));
    let shared = Arc::clone(&counter);
    let source: HandleSource =
        Arc::new(move || Some(format!("handle-{}", shared.fetch_add(1, Ordering::Relaxed))));
    (source, counter)
}

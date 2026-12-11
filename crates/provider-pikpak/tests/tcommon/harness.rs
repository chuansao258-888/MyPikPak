#![allow(dead_code)]

use super::fakes::{ContentFake, FixedClock, ObjectFake, counter_handles};
use crate::common::{Clock, Fake, clocked, resp, timed};
use mypikpak_core::transfers::ports::{
    Clock as CoreClock, TransferRemote, UploadPart, UploadPlan, UploadRemote, UploadResult,
    UploadTarget, UploadWrite,
};
use mypikpak_domain::{
    error::DomainError,
    transfers::{DownloadSource, DownloadStream, OperationId, UploadReceipt},
};
use mypikpak_provider_pikpak::{PikPakDownload, PikPakUpload};
use serde_json::Value;
use std::sync::{Arc, Mutex};

pub const MIB: u64 = 1024 * 1024;
pub const PART_BYTES_MAX: u64 = 8 * MIB;
pub const UPLOAD_PARTS_MAX: u64 = 10_000;
pub const LIMIT: u64 = PART_BYTES_MAX * UPLOAD_PARTS_MAX;
pub const NOW: u64 = 1_000_000;

pub fn bytes(len: usize) -> Vec<u8> {
    (0..len).map(|index| (index % 251) as u8).collect()
}

pub fn account() -> String {
    "acct".to_owned()
}

// ---------------------------------------------------------------------------
// Download side
// ---------------------------------------------------------------------------

pub type Downloader = PikPakDownload<Fake, ContentFake, Clock>;

pub fn downloader_at(
    bodies: Vec<Value>,
    content: ContentFake,
    clock: FixedClock,
) -> (Downloader, Fake, ContentFake) {
    downloader_with(bodies, content, clock)
}

pub fn downloader(bodies: Vec<Value>, content: ContentFake) -> (Downloader, Fake, ContentFake) {
    downloader_with(bodies, content, FixedClock::new(NOW))
}

fn downloader_with(
    bodies: Vec<Value>,
    content: ContentFake,
    clock: FixedClock,
) -> (Downloader, Fake, ContentFake) {
    let api = Fake::ok(bodies.into_iter().map(|body| resp(200, body)).collect());
    let (_delays, sleeper) = clocked();
    let (handles, _counter) = counter_handles();
    let clock: Arc<dyn CoreClock> = Arc::new(clock);
    (
        PikPakDownload::with_sleeper(
            api.clone(),
            Arc::new(content.clone()),
            clock,
            handles,
            sleeper,
        ),
        api,
        content,
    )
}

pub async fn resolve(dl: &Downloader, id: &str) -> Result<DownloadSource, DomainError> {
    timed(dl.resolve_source(&account(), &mypikpak_domain::drive::EntryId(id.to_owned()))).await
}

pub fn opened(result: Result<DownloadStream, DomainError>) -> DownloadStream {
    match result {
        Ok(stream) => stream,
        Err(error) => panic!("open_stream failed: {error:?}"),
    }
}

pub fn open_err(result: Result<DownloadStream, DomainError>) -> DomainError {
    match result {
        Ok(_) => panic!("open_stream unexpectedly succeeded"),
        Err(error) => error,
    }
}

// ---------------------------------------------------------------------------
// Upload side
// ---------------------------------------------------------------------------

pub type Uploader = PikPakUpload<Fake, ObjectFake, Clock>;

pub struct UploadHarness {
    pub up: Uploader,
    pub api: Fake,
    pub object: ObjectFake,
    pub delays: Arc<Mutex<Vec<u64>>>,
}

pub fn harness(bodies: Vec<Value>) -> UploadHarness {
    harness_with_object(bodies, ObjectFake::new())
}

pub fn harness_with_object(bodies: Vec<Value>, object: ObjectFake) -> UploadHarness {
    let api = Fake::ok(bodies.into_iter().map(|body| resp(200, body)).collect());
    harness_with_api(api, object)
}

/// A harness over a pre-scripted API fake (statuses and transport errors
/// included) — for the TRF-U05 create re-send flows.
pub fn harness_with_api(api: Fake, object: ObjectFake) -> UploadHarness {
    let (delays, sleeper) = clocked();
    let (handles, _counter) = counter_handles();
    let up = PikPakUpload::with_sleeper(api.clone(), Arc::new(object.clone()), handles, sleeper);
    UploadHarness {
        up,
        api,
        object,
        delays,
    }
}

pub fn target(relative_dir: &str) -> UploadTarget {
    UploadTarget {
        folder: None,
        folder_group: "group-1".to_owned(),
        relative_dir: relative_dir.to_owned(),
        name: "a.bin".to_owned(),
    }
}

pub fn write<'a>(
    operation: &'a OperationId,
    target: &'a UploadTarget,
    size: u64,
) -> UploadWrite<'a> {
    UploadWrite {
        operation,
        target,
        size,
        hash: "hash-1",
    }
}

pub fn plan_label(plan: &UploadPlan) -> &'static str {
    match plan {
        UploadPlan::InstantHit => "InstantHit",
        UploadPlan::Whole => "Whole",
        UploadPlan::Parts { .. } => "Parts",
    }
}

pub fn plan_err(result: Result<UploadPlan, DomainError>) -> DomainError {
    match result {
        Ok(plan) => panic!("unexpected plan {}", plan_label(&plan)),
        Err(error) => error,
    }
}

pub async fn probe(
    h: &UploadHarness,
    operation: &str,
    tgt: &UploadTarget,
    size: u64,
) -> Result<UploadPlan, DomainError> {
    let operation = OperationId(operation.to_owned());
    timed(h.up.probe_instant(&account(), &write(&operation, tgt, size))).await
}

pub async fn commit(
    h: &UploadHarness,
    operation: &str,
    tgt: &UploadTarget,
    size: u64,
) -> Result<UploadReceipt, DomainError> {
    let operation = OperationId(operation.to_owned());
    timed(h.up.commit_instant(&account(), &write(&operation, tgt, size))).await
}

pub async fn whole(
    h: &UploadHarness,
    operation: &str,
    tgt: &UploadTarget,
    size: u64,
    body: Vec<u8>,
) -> Result<UploadReceipt, DomainError> {
    let operation = OperationId(operation.to_owned());
    timed(h.up.upload_whole(&account(), &write(&operation, tgt, size), body)).await
}

#[allow(clippy::too_many_arguments)]
pub async fn part(
    h: &UploadHarness,
    operation: &str,
    tgt: &UploadTarget,
    size: u64,
    offset: u64,
    len: usize,
    session: Option<&str>,
    last: bool,
) -> Result<(String, u64, Option<UploadReceipt>), DomainError> {
    let operation = OperationId(operation.to_owned());
    timed(h.up.upload_part(
        &account(),
        &write(&operation, tgt, size),
        UploadPart {
            offset,
            bytes: bytes(len).into(),
            session,
            last,
            part_number: None,
        },
    ))
    .await
}

pub async fn result(h: &UploadHarness, operation: &str) -> UploadResult {
    let operation = OperationId(operation.to_owned());
    timed(h.up.get_upload_result(&account(), &operation))
        .await
        .unwrap()
}

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};

use mypikpak_core::{
    retry::{PollSpec, PollState, PollTick, RetryPolicy, run_poller_with_state, run_retry},
    sync::lock,
    transfers::ports::{UploadPlan, UploadWrite},
};
use mypikpak_domain::{
    drive::EntryId, error::DomainError, http::HttpClass, transfers::UploadReceipt,
};

use crate::ops::client::Client;
use crate::ops::upload::diag;
use crate::ops::upload::paced::PacedFile;
use crate::transport::{ApiHost, ApiRequest, ApiTransport, ObjectCredentials, ObjectPart, Sleeper};
use crate::wire::{TaskPhase, decode_entry, decode_task};

/// PV-19: the in-memory direct-link handle map is bounded; the oldest
/// entries are evicted first and their tokens become expired for core.
pub(crate) const DOWNLOAD_HANDLE_CAP: usize = crate::transport::tuning::DOWNLOAD_HANDLE_CAP;
/// PV-24: in-memory upload sessions are bounded the same way.
pub(crate) const UPLOAD_SESSION_CAP: usize = crate::transport::tuning::UPLOAD_SESSION_CAP;
/// PV-27: resolved folder paths are cached per account, target folder and path
/// (`ops/folder_path.rs`) with a bounded map.
pub(crate) const FOLDER_CACHE_CAP: usize = crate::transport::tuning::FOLDER_CACHE_CAP;

/// Insert into a map keeping the cap on a FIFO order of keys.
pub(crate) fn insert_bounded<K, V>(
    map: &mut HashMap<K, V>,
    order: &mut VecDeque<K>,
    cap: usize,
    key: K,
    value: V,
) where
    K: Eq + std::hash::Hash + Clone,
{
    let fresh = map.insert(key.clone(), value).is_none();
    if fresh {
        if map.len() > cap
            && let Some(oldest) = order.pop_front()
        {
            map.remove(&oldest);
        }
        order.push_back(key);
    }
}

/// A resumable upload kept entirely in adapter memory (PV-24). The
/// `tokio::Mutex` is the per-session async lock; the guard is the only
/// place an await may run while session state is held.
pub(crate) type Session = Arc<tokio::sync::Mutex<UploadSession>>;

pub(crate) struct UploadSession {
    pub plan: UploadPlan,
    /// `Some` only for the instant-hit plan; cached for `commit_instant`
    /// and reconcile (PV-21).
    pub instant_receipt: Option<UploadReceipt>,
    pub credentials: Option<ObjectCredentials>,
    pub task_id: Option<String>,
    pub remote_file_id: Option<String>,
    pub upload_id: Option<String>,
    pub next_offset: u64,
    pub parts: BTreeMap<u32, ObjectPart>,
    /// The most recent completed segment: replaying exactly this offset
    /// and length returns this recorded result (PV-24).
    pub last_segment: Option<(u64, u64, Option<UploadReceipt>)>,
    /// Set before `complete` is sent (PV-26: `Absent` only while false).
    pub complete_sent: bool,
    /// PV-30: set before the whole-file PUT is issued; a PUT that left
    /// without a clear 4xx answer may have landed, so reconcile must
    /// query the task instead of answering `Absent`.
    pub put_attempted: bool,
    pub receipt: Option<UploadReceipt>,
    /// LUP-B18: the requested file name, so a folder job's receipt is
    /// synthesized without an entry read.
    pub name: String,
}

impl UploadSession {
    pub fn resumable(
        plan: UploadPlan,
        credentials: ObjectCredentials,
        task_id: String,
        remote_file_id: Option<String>,
        name: String,
    ) -> Self {
        Self {
            plan,
            instant_receipt: None,
            credentials: Some(credentials),
            task_id: Some(task_id),
            remote_file_id,
            upload_id: None,
            next_offset: 0,
            parts: BTreeMap::new(),
            last_segment: None,
            complete_sent: false,
            put_attempted: false,
            receipt: None,
            name,
        }
    }

    pub fn instant(receipt: UploadReceipt, name: String) -> Self {
        Self {
            plan: UploadPlan::InstantHit,
            instant_receipt: Some(receipt),
            credentials: None,
            task_id: None,
            remote_file_id: None,
            upload_id: None,
            next_offset: 0,
            parts: BTreeMap::new(),
            last_segment: None,
            complete_sent: false,
            put_attempted: false,
            receipt: None,
            name,
        }
    }

    /// PV-31: once the receipt is settled the temporary credentials and
    /// the multipart uploadId are dropped; the session keeps only the
    /// receipt.
    pub fn forget_credentials(&mut self) {
        self.credentials = None;
        self.upload_id = None;
        self.parts.clear();
    }
}

pub(crate) type SessionKey = (String, String);

#[derive(Default)]
pub(crate) struct SessionStore {
    by_operation: HashMap<SessionKey, (String, Session, UploadPlan)>,
    by_handle: HashMap<String, (SessionKey, Session)>,
    order: VecDeque<SessionKey>,
}

impl SessionStore {
    pub fn get(&self, key: &SessionKey) -> Option<(String, Session, UploadPlan)> {
        self.by_operation.get(key).cloned()
    }

    /// PV-31: the handle resolves together with the session key that
    /// owns it, so a foreign handle can be refused without touching its
    /// session.
    pub fn handle(&self, handle: &str) -> Option<(SessionKey, Session)> {
        self.by_handle.get(handle).cloned()
    }

    /// PV-24: the handle is a fresh random value from the injected
    /// source and carries no uploadId or credential material; evicting a
    /// session must drop its handle from both views.
    pub fn insert(&mut self, key: SessionKey, handle: String, plan: UploadPlan, session: Session) {
        if !self.by_operation.contains_key(&key) {
            while self.by_operation.len() >= UPLOAD_SESSION_CAP {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                if let Some((old_handle, _, _)) = self.by_operation.remove(&oldest) {
                    self.by_handle.remove(&old_handle);
                }
            }
            self.order.push_back(key.clone());
        }
        self.by_operation
            .insert(key.clone(), (handle.clone(), Arc::clone(&session), plan));
        self.by_handle.insert(handle, (key, session));
    }

    pub fn remove(&mut self, key: &SessionKey) -> Option<(String, Session, UploadPlan)> {
        let removed = self.by_operation.remove(key)?;
        self.order.retain(|known| known != key);
        self.by_handle.remove(&removed.0);
        Some(removed)
    }

    pub fn len(&self) -> usize {
        self.by_operation.len()
    }
}

// --- PV-22 plan and TRN-10/11 request machinery (kept out of ops/upload.rs
// for the 500-line file limit; both files own one upload concern each).

/// TRF-U08 (I-10, resolve-to-official): single-put uploads stop at one part —
/// the 1 MiB `oss_part_size` floor — so anything larger always goes multipart.
/// (The old 5 MiB threshold contradicted the comment above `oss_part_size`
/// and the ali-oss rule `size <= partSize`.)
pub const WHOLE_UPLOAD_MAX_BYTES: u64 = MIB;
/// PV-22 / TRN-11: registered part ceiling (the OSS 10 000-part limit).
pub const UPLOAD_PARTS_MAX: u64 = crate::transport::tuning::UPLOAD_PARTS_MAX;
const MIB: u64 = 1024 * 1024;

/// TRF-U05 (c): waits before each TRN-10 create re-send (up to 3 re-sends).
pub(crate) const CREATE_RESEND_MS: [u64; 3] = crate::transport::tuning::CREATE_RESEND_MS;
/// TRF-U05 (d): waits before each `complete` re-send (up to 2 re-sends).
pub(crate) const COMPLETE_RESEND_MS: [u64; 2] = crate::transport::tuning::COMPLETE_RESEND_MS;
/// TRF-U05 (e): waits before each receipt read retry (up to 3 retries).
pub(crate) const RECEIPT_RETRY_MS: [u64; 3] = crate::transport::tuning::RECEIPT_RETRY_MS;
const RECEIPT_RETRY_POLICY: RetryPolicy = crate::transport::tuning::RECEIPT_RETRY_POLICY;

const UPLOAD_POLL_INITIAL_MS: u64 = crate::transport::tuning::UPLOAD_POLL_INITIAL_MS;
const UPLOAD_POLL_MAX_MS: u64 = crate::transport::tuning::UPLOAD_POLL_MAX_MS;
/// PV-24: upload finalization gets a registered 10-minute polling budget
/// (wider than the 60 s of ordinary async writes, PV-08).
const UPLOAD_POLL_TOTAL_MS: u64 = crate::transport::tuning::UPLOAD_POLL_TOTAL_MS;

/// TRN-11 plan formula (resolve-to-official): the part size follows the OSS
/// policy `oss_part_size` — 1 MiB, growing to `ceil(size / 10000)` only past
/// the ~10.49 GB ten-thousand-part ceiling — which supersedes the earlier PV-22
/// 4–8 MiB clamp. No size is refused up front: the server enforces the
/// account's per-file cap, and `upload.rs` still guards the 10 000-part runtime
/// ceiling.
pub fn upload_plan(size: u64) -> Result<UploadPlan, DomainError> {
    if size <= WHOLE_UPLOAD_MAX_BYTES {
        return Ok(UploadPlan::Whole);
    }
    let part_bytes = crate::transport::oss::oss_part_size(size);
    Ok(UploadPlan::Parts {
        part_bytes: part_bytes as usize,
    })
}

pub(crate) enum PollAnswer {
    Completed(Option<String>),
    Failed,
    TimedOut,
}

struct UploadWaitState<'a, T: ApiTransport, S: Sleeper> {
    client: &'a Client<T, S>,
    file: &'a PacedFile<'a>,
    task_id: &'a str,
    delay: u64,
    elapsed: u64,
    poll: u32,
    outcome: Option<PollAnswer>,
}

/// CLD-03 poll with the 10-minute upload budget (PV-24).
pub(crate) async fn wait_upload_task<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    file: &PacedFile<'_>,
    task_id: &str,
) -> PollAnswer {
    // The first question also waits: a task is never done at once.
    let first = UPLOAD_POLL_INITIAL_MS.min(UPLOAD_POLL_TOTAL_MS);
    client.sleeper().sleep(first).await;
    crate::ops::upload::stats::record_wait_ms(first);
    let mut state = UploadWaitState {
        client,
        file,
        task_id,
        delay: UPLOAD_POLL_INITIAL_MS
            .saturating_mul(2)
            .min(UPLOAD_POLL_MAX_MS),
        elapsed: first,
        poll: 0,
        outcome: None,
    };
    // The poller driver owns stop/cancellation (a dropped future cancels);
    // pacing stays on the injected Sleeper seam so the 300 ms..5 s schedule keeps
    // its deterministic test clock.
    let spec = PollSpec::new(0);
    let _ = run_poller_with_state(
        &mut state,
        spec,
        |state: &mut UploadWaitState<'_, T, S>, _poll: PollState| {
            let client = state.client;
            let file = state.file;
            let task_id = state.task_id;
            Box::pin(async move {
                state.poll = state.poll.saturating_add(1);
                let poll = state.poll;
                let stage = diag::UploadStage::new("poll", poll);
                let mut get = crate::ops::client::request("GET", "/drive/v1/tasks", vec![], None);
                get.push_segment(task_id);
                match file.read(client, get).await {
                    Ok(response) => {
                        if let Ok(task) = decode_task(&response.body) {
                            match task.phase {
                                Some(TaskPhase::Complete) => {
                                    stage.done("complete", "ok");
                                    state.outcome = Some(PollAnswer::Completed(
                                        task.file_id.filter(|id| !id.is_empty()),
                                    ));
                                    return PollTick::Stop;
                                }
                                Some(TaskPhase::Error) => {
                                    stage.done("error", "fail");
                                    state.outcome = Some(PollAnswer::Failed);
                                    return PollTick::Stop;
                                }
                                _ => stage.poll_pending(),
                            }
                        } else {
                            stage.done("invalid", "retry");
                        }
                    }
                    // Same rule as PV-08/PV-15: transient answers keep burning
                    // budget; definitive rejections end the wait as unknown.
                    // TRF-U05 (e): `drive_timeout` joins the transient set.
                    Err((error, wire)) => {
                        let refusal = wire.as_ref().and_then(|w| {
                            crate::ops::upload::RefusalMeta::from_response(
                                w.status,
                                w.code.as_deref(),
                                w.retry_after_ms,
                            )
                        });
                        stage.done_with_refusal(&diag::error_tag(&error), "retry", refusal);
                        // LUP-B23/B24: a closed gate ends the wait; the task
                        // is asked once when the file starts again.
                        if file.is_cut()
                            || !matches!(
                                error,
                                DomainError::NetworkFailed
                                    | DomainError::DriveNotFound
                                    | DomainError::RateLimited
                                    | DomainError::RateLimitedFor(_)
                                    | DomainError::DriveTimeout
                            )
                        {
                            state.outcome = Some(PollAnswer::TimedOut);
                            return PollTick::Stop;
                        }
                    }
                }
                if state.elapsed >= UPLOAD_POLL_TOTAL_MS {
                    diag::UploadStage::new("poll", poll).done("budget", "fail");
                    state.outcome = Some(PollAnswer::TimedOut);
                    return PollTick::Stop;
                }
                let pause = state.delay.min(UPLOAD_POLL_TOTAL_MS - state.elapsed);
                client.sleeper().sleep(pause).await;
                crate::ops::upload::stats::record_wait_ms(pause);
                state.elapsed += pause;
                state.delay = (state.delay.saturating_mul(2)).min(UPLOAD_POLL_MAX_MS);
                PollTick::Active
            })
        },
    )
    .await;
    state.outcome.unwrap_or(PollAnswer::TimedOut)
}

/// TRF-U05 (a)/(d): one CLD-03 query, no budget loop. Anything other than a
/// readable phase answer is `TimedOut` = "not proven", never a fake failure.
pub(crate) async fn query_upload_task_once<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    file: &PacedFile<'_>,
    task_id: &str,
) -> PollAnswer {
    let mut get = crate::ops::client::request("GET", "/drive/v1/tasks", vec![], None);
    get.push_segment(task_id);
    match file.read(client, get).await {
        Ok(response) => match decode_task(&response.body) {
            Ok(task) if task.phase == Some(TaskPhase::Complete) => {
                PollAnswer::Completed(task.file_id.filter(|id| !id.is_empty()))
            }
            Ok(task) if task.phase == Some(TaskPhase::Error) => PollAnswer::Failed,
            _ => PollAnswer::TimedOut,
        },
        Err(_) => PollAnswer::TimedOut,
    }
}

/// TRN-10 request body (WEB_OBSERVED shape; no account text beyond the
/// picker-supplied name and hash). When resuming an existing remote file,
/// `remote_file_id` is sent as `id` so PikPak refreshes STS credentials
/// without creating a duplicate file.
pub(crate) fn probe_request(
    parent_id: &str,
    write: &UploadWrite<'_>,
    remote_file_id: Option<&str>,
) -> ApiRequest {
    let mut body = serde_json::json!({
        "kind": "drive#file",
        "name": write.target.name,
        "size": write.size,
        "hash": write.hash,
        "parent_id": parent_id,
        "upload_type": "UPLOAD_TYPE_RESUMABLE",
        "folder_type": "NORMAL",
        "resumable": { "provider": "PROVIDER_ALIYUN" },
    });
    if let Some(id) = remote_file_id.filter(|id| !id.is_empty()) {
        body["id"] = serde_json::Value::String(id.to_owned());
    }
    ApiRequest {
        method: "POST".to_owned(),
        host: ApiHost::Drive,
        path: "/drive/v1/files".to_owned(),
        segments: vec![],
        query: vec![],
        headers: vec![],
        body: Some(body),
    }
}

/// PV-24: read the finished entry to build the receipt; any unreadable
/// answer is `None` so callers fall back to the ambiguous outcome.
/// TRF-U05 (e): a failed read is retried 3 times (1/2/4 s) — the bytes have
/// already landed, so giving up after one lost read is a fake ambiguity.
pub(crate) async fn read_receipt<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    file: &PacedFile<'_>,
    file_id: Option<&str>,
) -> Option<UploadReceipt> {
    let file_id = file_id.filter(|id| !id.is_empty())?;
    struct ReceiptRetry<'a, T: ApiTransport, S: Sleeper> {
        client: &'a Client<T, S>,
        file: &'a PacedFile<'a>,
        file_id: &'a str,
        read: u32,
    }
    let mut state = ReceiptRetry {
        client,
        file,
        file_id,
        read: 0,
    };
    struct ReceiptSleeper<'s, S: Sleeper>(&'s S);
    impl<S: Sleeper> mypikpak_core::retry::Sleeper for ReceiptSleeper<'_, S> {
        // reuse-ignore: Sleeper::sleep trait impl billing upload receipt retry waits (LUP-B01)
        fn sleep<'a>(
            &'a self,
            millis: u64,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
            let inner: &'a S = self.0;
            Box::pin(async move {
                inner.sleep(millis).await;
                crate::ops::upload::stats::record_wait_ms(millis);
            })
        }
    }
    let sleeper = ReceiptSleeper(client.sleeper());
    let result = run_retry(
        &RECEIPT_RETRY_POLICY,
        false,
        &sleeper,
        &mut state,
        |state: &mut ReceiptRetry<'_, T, S>| {
            state.read = state.read.saturating_add(1);
            let read = state.read;
            let client = state.client;
            let file = state.file;
            let file_id = state.file_id;
            Box::pin(async move {
                if file.check_read().is_err() {
                    return Err(true);
                }
                let stage = diag::UploadStage::new("receipt", read);
                match read_entry(client, file, file_id).await {
                    Ok(receipt) => {
                        stage.ok();
                        Ok(receipt)
                    }
                    Err(wire) => {
                        let cut = file.check_read().is_err();
                        let refusal = wire.as_ref().and_then(|w| {
                            crate::ops::upload::RefusalMeta::from_response(
                                w.status,
                                w.code.as_deref(),
                                w.retry_after_ms,
                            )
                        });
                        let outcome = if !cut && read <= RECEIPT_RETRY_MS.len() as u32 {
                            "retry"
                        } else {
                            "fail"
                        };
                        stage.done_with_refusal("missing", outcome, refusal);
                        Err(cut)
                    }
                }
            })
        },
        |cut| {
            if *cut {
                HttpClass::InvalidInput
            } else {
                HttpClass::Retryable {
                    retry_after_ms: None,
                }
            }
        },
    )
    .await;
    result.ok()
}

async fn read_entry<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    file: &PacedFile<'_>,
    file_id: &str,
) -> Result<UploadReceipt, Option<crate::wire::WireError>> {
    let mut get = crate::ops::client::request("GET", "/drive/v1/files", vec![], None);
    get.push_segment(file_id);
    let response = file.read(client, get).await.map_err(|(_, wire)| wire)?;
    let wire = crate::wire::decode_file(&response.body).map_err(|_| None)?;
    let entry = decode_entry(&wire).map_err(|_| None)?;
    if entry.name.is_empty() {
        return Err(None);
    }
    Ok(UploadReceipt {
        remote_entry_id: EntryId(file_id.to_owned()),
        final_name: entry.name,
    })
}

/// PV5-06 (Claude ruling): two concurrent `probe_instant` calls of one
/// operation must not both send the TRN-10 write. The locks are per
/// operation key and live only while a probe holds them (`Weak`
/// registry), so the map is bounded by in-flight probes.
/// The same `Weak` registry serves PV-27 per-path folder locks.
pub(crate) struct KeyedLocks<K> {
    locks: Mutex<HashMap<K, Weak<tokio::sync::Mutex<()>>>>,
}

pub(crate) type OperationLocks = KeyedLocks<SessionKey>;

impl<K> Default for KeyedLocks<K> {
    fn default() -> Self {
        Self {
            locks: Mutex::new(HashMap::new()),
        }
    }
}

impl<K: Eq + std::hash::Hash + Clone> KeyedLocks<K> {
    pub(crate) fn get(&self, key: &K) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = lock(&self.locks);
        locks.retain(|_, weak| weak.strong_count() > 0);
        match locks.get(key).and_then(Weak::upgrade) {
            Some(existing) => existing,
            None => {
                let fresh = Arc::new(tokio::sync::Mutex::new(()));
                locks.insert(key.clone(), Arc::downgrade(&fresh));
                fresh
            }
        }
    }
}

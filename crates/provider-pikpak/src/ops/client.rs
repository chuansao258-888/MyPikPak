use std::collections::VecDeque;
use std::future::Future;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use mypikpak_core::sync::lock;
use mypikpak_domain::{
    drive::{BatchItemResult, DriveFacet, EntryId, MutationOutcome},
    error::DomainError,
    http::ErrorSignal,
    time::{format_rfc3339_ms_with_offset, parse_rfc3339_utc_ms},
};
use serde::Serialize;
use serde_json::Value;

use crate::ops::task_wait::{TaskOutcome, wait_for_task};
use crate::wire::{self, FileWire, WireError, decode_file};
use crate::{
    http_port::RETRY_AFTER_MS_FIELD,
    transport::{ApiHost, ApiRequest, ApiResponse, ApiTransport, Sleeper, TokioSleeper, classify},
};

/// Registered batch limit (PV-08 rule set): larger id batches are split in
/// order and the remaining chunks are not sent after an ambiguous chunk.
pub use crate::transport::tuning::WRITE_BATCH_IDS_MAX;

const MAX_READ_ATTEMPTS: u8 = crate::transport::tuning::MAX_READ_ATTEMPTS;
const RETRY_INITIAL_DELAY_MS: u64 = crate::transport::tuning::RETRY_INITIAL_DELAY_MS;
const RETRY_MAX_DELAY_MS: u64 = crate::transport::tuning::RETRY_MAX_DELAY_MS;
const TOKEN_SCOPE_CAP: usize = crate::transport::tuning::TOKEN_SCOPE_CAP;
use crate::transport::tuning::{PIKPAK_SERVER_OFFSET_SECS, RETRY_JITTER_SEQUENCE};
pub(crate) const ROOT_LABEL: &str = "全部文件";

/// One `/drive/v1/files` page: rows that survived decoding plus the
/// field-level reasons of the rows that did not (R59-B-F2).
pub(crate) struct FileRows {
    pub(crate) files: Vec<FileWire>,
    pub(crate) rejected: Vec<&'static str>,
    pub(crate) next: Option<String>,
    pub(crate) sync_time: Option<String>,
}

pub(crate) fn matches_category(
    category: mypikpak_domain::drive::EntryCategory,
    filter: mypikpak_domain::drive::FilterCategory,
) -> bool {
    use mypikpak_domain::drive::{EntryCategory, FilterCategory};
    match filter {
        FilterCategory::All => true,
        FilterCategory::Folder => category == EntryCategory::Folder,
        FilterCategory::Video => category == EntryCategory::Video,
        FilterCategory::File => category != EntryCategory::Folder,
    }
}

#[derive(Serialize)]
struct Eq<T> {
    eq: T,
}
#[derive(Serialize)]
struct In<'a> {
    r#in: &'a str,
}
#[derive(Serialize)]
struct Gt {
    gt: String,
}

impl TryFrom<&str> for Gt {
    type Error = DomainError;

    /// LC-7: the server takes only `YYYY-MM-DDTHH:MM:SS.mmm+08:00` here and
    /// answers every other shape with 404, so this is the only way to build a
    /// time bound. A watermark in that form comes out byte-identical.
    // reuse-ignore: calls the shared parse and offset formatter; the UTC `Z` form is what the server refuses
    fn try_from(value: &str) -> Result<Self, DomainError> {
        let epoch_ms = parse_rfc3339_utc_ms(Some(value)).ok_or(DomainError::InvalidInput)?;
        Ok(Self {
            gt: format_rfc3339_ms_with_offset(epoch_ms, PIKPAK_SERVER_OFFSET_SECS),
        })
    }
}
#[derive(Serialize)]
struct FileFilters<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    trashed: Option<Eq<bool>>,
    phase: Eq<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_tag: Option<In<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    modified_time: Option<Gt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    created_time: Option<Gt>,
}

pub(crate) fn filters(
    trashed: Option<bool>,
    facet: Option<DriveFacet>,
    sync_time: Option<&str>,
) -> Result<String, DomainError> {
    filters_with_created(trashed, facet, sync_time, None)
}

pub(crate) fn filters_with_created(
    trashed: Option<bool>,
    facet: Option<DriveFacet>,
    sync_time: Option<&str>,
    created_after: Option<&str>,
) -> Result<String, DomainError> {
    serialize_filters(&FileFilters {
        trashed: trashed.map(|value| Eq { eq: value }),
        phase: Eq {
            eq: "PHASE_TYPE_COMPLETE",
        },
        system_tag: (facet == Some(DriveFacet::Starred)).then_some(In { r#in: "STAR" }),
        modified_time: sync_time.map(Gt::try_from).transpose()?,
        created_time: created_after.map(Gt::try_from).transpose()?,
    })
}

fn serialize_filters(value: &impl Serialize) -> Result<String, DomainError> {
    serde_json::to_string(value).map_err(|_| DomainError::DriveInvalidResponse)
}

pub(crate) fn succeeded_item(id: &EntryId) -> BatchItemResult {
    BatchItemResult {
        entry_id: id.clone(),
        name: String::new(),
        outcome: MutationOutcome::Succeeded,
        final_name: None,
        code: None,
        receipt: None,
    }
}

pub(crate) fn failed_item(id: &EntryId, code: &str) -> BatchItemResult {
    BatchItemResult {
        entry_id: id.clone(),
        name: String::new(),
        outcome: MutationOutcome::Failed,
        final_name: None,
        code: Some(code.to_owned()),
        receipt: None,
    }
}

pub(crate) fn unknown_item(id: &EntryId) -> BatchItemResult {
    BatchItemResult {
        entry_id: id.clone(),
        name: String::new(),
        outcome: MutationOutcome::Unknown,
        final_name: None,
        code: Some("ambiguous".to_owned()),
        receipt: None,
    }
}

/// Stable item-level code for a definite `DomainError` (PV-16); no account
/// or provider text is carried through (PV-03/PV-12).
pub(crate) fn definite_error_code(error: DomainError) -> &'static str {
    match error {
        DomainError::AuthExpired => "auth_expired",
        DomainError::PermissionDenied => "permission_denied",
        DomainError::DriveNotFound => "drive_not_found",
        DomainError::InvalidInput => "invalid_input",
        DomainError::NetworkFailed => "network_failed",
        DomainError::DriveSpaceFull => "drive_space_full",
        DomainError::TrafficQuotaReached => "traffic_quota_reached",
        DomainError::DailyTaskLimit => "daily_task_limit",
        DomainError::UploadLimitExceeded => "upload_limit_exceeded",
        DomainError::MutationUnknown => "ambiguous",
        _ => "definite_failure",
    }
}

pub(crate) fn string_ids(ids: &[EntryId]) -> Vec<String> {
    ids.iter().map(|id| id.0.clone()).collect()
}

/// LIB-R1-3 / LUP-B03: a failed PikPak write keeps its definite/ambiguous error
/// plus the HTTP status, server code, and `Retry-After` hint.
pub(crate) struct WriteFailure {
    pub(crate) error: DomainError,
    pub(crate) status: Option<u16>,
    pub(crate) server_code: Option<String>,
    pub(crate) retry_after_ms: Option<u64>,
}

/// A slowdown that names its wait keeps the wait.
fn with_retry_hint(error: DomainError, retry_after_ms: Option<u64>) -> DomainError {
    match (error, retry_after_ms) {
        (DomainError::RateLimited, Some(ms)) => DomainError::RateLimitedFor(ms),
        (error, _) => error,
    }
}

/// The error of a failed read. LIB-R1-3: its own server code joins the `[api]`
/// line, so a 4xx that collapses into InvalidInput still says why (e.g.
/// file_not_found, quota_scope_invalid).
fn failed_read(
    response: &ApiResponse,
    signal: &ErrorSignal,
    diag: &mut ReadDiag,
) -> (DomainError, Option<WireError>) {
    let wire = wire::error::parse(response.status, &response.body);
    diag.server_code = wire.code.clone();
    diag.server_error_code = wire.error_code;
    let error = classify::map_signal(signal, false, classify::ErrorPolicy::Api);
    (with_retry_hint(error, wire.retry_after_ms), Some(wire))
}

pub struct Client<T: ApiTransport, S: Sleeper = TokioSleeper> {
    transport: T,
    sleeper: S,
    token_scopes: Mutex<VecDeque<(String, String)>>,
}

impl<T: ApiTransport> Client<T, TokioSleeper> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            sleeper: TokioSleeper,
            token_scopes: Mutex::default(),
        }
    }
}

pub(crate) fn request(
    method: &str,
    path: impl Into<String>,
    query: Vec<(String, String)>,
    body: Option<Value>,
) -> ApiRequest {
    ApiRequest {
        method: method.into(),
        host: ApiHost::Drive,
        path: path.into(),
        segments: vec![],
        query,
        headers: vec![],
        body,
    }
}

pub(crate) fn add_query(query: &mut Vec<(String, String)>, key: &str, value: impl Into<String>) {
    query.push((key.to_owned(), value.into()));
}

impl<T: ApiTransport, S: Sleeper> Client<T, S> {
    pub fn with_sleeper(transport: T, sleeper: S) -> Self {
        Self {
            transport,
            sleeper,
            token_scopes: Mutex::default(),
        }
    }

    pub(crate) fn sleeper(&self) -> &S {
        &self.sleeper
    }

    /// PV-09: only reads retry, 3 attempts, 100 ms exponential to 2 s.
    pub(crate) async fn read(&self, request: ApiRequest) -> Result<ApiResponse, DomainError> {
        self.read_detailed(request, None)
            .await
            .map_err(|(error, _)| error)
    }

    /// `read` keeping the parsed `WireError` of the failed response so
    /// business codes outside the generic PV-04 table (archive token
    /// renewal, PV4-10) stay inspectable at the owning boundary. The `watch` of
    /// an upload sees every answer (`None`: no answer came) and says whether
    /// this read may still repeat (LUP-B22).
    pub(crate) async fn read_detailed(
        &self,
        request: ApiRequest,
        watch: Option<&dyn ReadWatch>,
    ) -> Result<ApiResponse, (DomainError, Option<WireError>)> {
        let saw = |answer: Option<&ApiResponse>| watch.map_or(Ok(true), |watch| watch.saw(answer));
        // DIAG-2: one redacted timing line per read (guard records on drop).
        let mut diag = ReadDiag::new(&request);
        let mut delay = RETRY_INITIAL_DELAY_MS;
        for attempt in 0..MAX_READ_ATTEMPTS {
            if let Some(watch) = watch {
                watch.may_send().map_err(|error| (error, None))?;
            }
            diag.attempts = attempt + 1;
            let (mut response, may_repeat) = match self.transport.send(request.clone()).await {
                Ok(response) => {
                    diag.status = Some(response.status);
                    let may_repeat = saw(Some(&response)).map_err(|error| (error, None))?;
                    (response, may_repeat)
                }
                Err(_) => {
                    if saw(None).map_err(|error| (error, None))? && attempt + 1 < MAX_READ_ATTEMPTS
                    {
                        diag.timed(self.sleeper.sleep(jittered_delay(delay, attempt)))
                            .await;
                        delay = (delay * 2).min(RETRY_MAX_DELAY_MS);
                        continue;
                    }
                    return Err((DomainError::NetworkFailed, None));
                }
            };
            if may_repeat {
                bound_read_hint(&mut response.body);
            }
            // SPC-B01: a quota refusal is never repeated by itself, even when
            // the status alone would retry (429, 5xx).
            let retryable = may_repeat
                && classify::read_repeats(response.status)
                && classify::signal_quota_refusal(&classify::signal_from_body(
                    response.status,
                    &response.body,
                ))
                .is_none();
            if !retryable || attempt + 1 == MAX_READ_ATTEMPTS {
                let signal = classify::signal_from_body(response.status, &response.body);
                let success = classify::is_success_status(response.status, 200..300);
                return if success {
                    Ok(response)
                } else {
                    Err(failed_read(&response, &signal, &mut diag))
                };
            }
            let retry_after = response
                .body
                .get(RETRY_AFTER_MS_FIELD)
                .and_then(Value::as_u64)
                .unwrap_or_default();
            diag.timed(self.sleeper.sleep(delay.max(retry_after))).await;
            delay = (delay * 2).min(RETRY_MAX_DELAY_MS);
        }
        Err((DomainError::NetworkFailed, None))
    }

    /// LIB-B45: one send. The wait for a task repeats it at its own interval.
    pub(crate) async fn read_task_poll(
        &self,
        request: ApiRequest,
    ) -> Result<ApiResponse, DomainError> {
        let mut diag = ReadDiag::new(&request);
        diag.attempts = 1;
        let response = self
            .transport
            .send(request)
            .await
            .map_err(|_| DomainError::NetworkFailed)?;
        diag.status = Some(response.status);
        if classify::is_success_status(response.status, 200..300) {
            return Ok(response);
        }
        let signal = classify::signal_from_body(response.status, &response.body);
        Err(failed_read(&response, &signal, &mut diag).0)
    }

    /// PV-09: a write is sent exactly once. PV-17: a transport failure, 408
    /// or any 5xx means the server may have applied the mutation, so the
    /// result is the ambiguous outcome the core ports express as
    /// `MutationUnknown`; 429 and the remaining 4xx are definite failures.
    pub(crate) async fn send_write(&self, request: ApiRequest) -> Result<ApiResponse, DomainError> {
        self.send_write_detailed(request)
            .await
            .map_err(|failure| failure.error)
    }

    /// LIB-R1-3: same write policy as [`send_write`], keeping the failed
    /// answer's HTTP status and PikPak server code so the upload stage line can
    /// diagnose a 4xx/5xx. Every failed write also records one redacted `[api]`
    /// line via the shared diagnostics.
    pub(crate) async fn send_write_detailed(
        &self,
        request: ApiRequest,
    ) -> Result<ApiResponse, WriteFailure> {
        let response = self
            .transport
            .send(request.clone())
            .await
            .map_err(|failure| WriteFailure {
                error: if failure.not_sent() {
                    DomainError::NetworkFailed
                } else {
                    DomainError::MutationUnknown
                },
                status: None,
                server_code: None,
                retry_after_ms: None,
            })?;
        let signal = classify::signal_from_body(response.status, &response.body);
        let success = classify::is_success(&signal);
        // SPC-F2: a 2xx write quota refusal is read here; a `phase` task is not one.
        let quota = (success && response.body.get("phase").is_none())
            .then(|| classify::signal_quota_refusal(&signal))
            .flatten();
        if success && quota.is_none() {
            return Ok(response);
        }
        let wire = wire::error::parse(response.status, &response.body);
        let mut detail = wire
            .code
            .as_deref()
            .map(|code| format!(" server_code={}", crate::api_diag::safe_server_code(code)))
            .unwrap_or_default();
        if let Some(code) = wire.error_code {
            detail.push_str(&format!(" server_error_code={code}"));
        }
        crate::api_diag::record(format!(
            "api method={} path={} status={}{}",
            request.method, request.path, response.status, detail,
        ));
        let error = quota
            .unwrap_or_else(|| classify::map_signal(&signal, true, classify::ErrorPolicy::Api));
        let error = with_retry_hint(error, wire.retry_after_ms);
        Err(WriteFailure {
            error,
            status: Some(response.status),
            server_code: wire.code,
            retry_after_ms: wire.retry_after_ms,
        })
    }

    async fn read_for(
        &self,
        request: ApiRequest,
        file: Option<&dyn ReadWatch>,
    ) -> Result<ApiResponse, DomainError> {
        self.read_detailed(request, file)
            .await
            .map_err(|(error, _)| error)
    }

    /// One drive list page with its rows already split into accepted files and
    /// the field-level reasons of the rows that could not be read (R59-B-F2).
    async fn page_rows(
        &self,
        query: Vec<(String, String)>,
        file: Option<&dyn ReadWatch>,
    ) -> Result<FileRows, DomainError> {
        let response = self
            .read_for(request("GET", "/drive/v1/files", query, None), file)
            .await?;
        let page =
            wire::decode_page(&response.body).map_err(|_| DomainError::DriveInvalidResponse)?;
        Ok(FileRows {
            files: page.files.unwrap_or_default(),
            rejected: page.rejected_rows,
            next: page.next_page_token.filter(|token| !token.is_empty()),
            sync_time: page.sync_time,
        })
    }

    pub(crate) async fn list_files_rows(
        &self,
        parent: &str,
        limit: u32,
        filter_json: String,
        cursor: Option<&str>,
    ) -> Result<FileRows, DomainError> {
        self.list_files_rows_for(parent, limit, filter_json, cursor, None)
            .await
    }

    async fn list_files_rows_for(
        &self,
        parent: &str,
        limit: u32,
        filter_json: String,
        cursor: Option<&str>,
        file: Option<&dyn ReadWatch>,
    ) -> Result<FileRows, DomainError> {
        // Page one is 100 rows and continuations are 500, so the token scope
        // binds the stable parent/filter pair, not the intentionally changing limit.
        let scope = format!("{}:{}:{}", parent.len(), parent, filter_json);
        if let Some(token) = cursor
            && lock(&self.token_scopes)
                .iter()
                .find(|(known, _)| known == token)
                .is_some_and(|(_, expected)| expected != &scope)
        {
            return Err(DomainError::DriveInvalidResponse);
        }
        let mut query = Vec::new();
        add_query(&mut query, "parent_id", parent);
        add_query(&mut query, "limit", limit.to_string());
        add_query(&mut query, "filters", filter_json);
        add_query(&mut query, "thumbnail_size", "SIZE_MEDIUM");
        if let Some(token) = cursor {
            add_query(&mut query, "page_token", token);
        }
        let rows = self.page_rows(query, file).await?;
        if let Some(token) = &rows.next {
            let mut scopes = lock(&self.token_scopes);
            if !scopes.iter().any(|(known, _)| known == token) {
                if scopes.len() == TOKEN_SCOPE_CAP {
                    scopes.pop_front();
                }
                scopes.push_back((token.clone(), scope));
            }
        }
        Ok(rows)
    }

    pub(crate) async fn list_files(
        &self,
        parent: &str,
        limit: u32,
        filter_json: String,
        cursor: Option<&str>,
    ) -> Result<(Vec<FileWire>, Option<String>, Option<String>), DomainError> {
        self.list_files_for(parent, limit, filter_json, cursor, None)
            .await
    }

    pub(crate) async fn list_files_for(
        &self,
        parent: &str,
        limit: u32,
        filter_json: String,
        cursor: Option<&str>,
        file: Option<&dyn ReadWatch>,
    ) -> Result<(Vec<FileWire>, Option<String>, Option<String>), DomainError> {
        let rows = self
            .list_files_rows_for(parent, limit, filter_json, cursor, file)
            .await?;
        Ok((rows.files, rows.next, rows.sync_time))
    }

    pub(crate) async fn fetch_file(&self, id: &str) -> Result<FileWire, DomainError> {
        self.fetch_file_for(id, None).await
    }

    pub(crate) async fn fetch_file_for(
        &self,
        id: &str,
        file: Option<&dyn ReadWatch>,
    ) -> Result<FileWire, DomainError> {
        let mut request = request("GET", "/drive/v1/files", vec![], None);
        request.push_segment(id);
        let response = self.read_for(request, file).await?;
        decode_file(&response.body).map_err(|_| DomainError::DriveInvalidResponse)
    }

    /// Batch read keeps the envelope strict but returns the rows it could not
    /// read as field-level reasons, so one bad row never loses the batch
    /// (R59-B-F2). DRV-05: `thumbnail_size` is a batch parameter (COL-3g-4).
    pub(crate) async fn batch_get_rows(
        &self,
        ids: &[EntryId],
        thumbnail_size: &str,
    ) -> Result<(Vec<FileWire>, Vec<&'static str>), DomainError> {
        if ids.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let mut query = Vec::with_capacity(ids.len() + 1);
        for id in ids {
            add_query(&mut query, "ids", &id.0);
        }
        add_query(&mut query, "thumbnail_size", thumbnail_size);
        let response = self
            .read(request("GET", "/drive/v1/files:batchGet", query, None))
            .await?;
        let page =
            wire::decode_page(&response.body).map_err(|_| DomainError::DriveInvalidResponse)?;
        Ok((page.files.unwrap_or_default(), page.rejected_rows))
    }

    /// Splits a batch at `WRITE_BATCH_IDS_MAX`, sending chunks in order.
    /// An ambiguous chunk marks its items `Unknown` and the remaining chunks
    /// are not sent (`Failed("not_sent")`). PV-16: a definite error in the
    /// first chunk returns the error; a later definite error keeps the
    /// earlier chunks' results, marks its own items `Failed(code)` and the
    /// unsent remainder `Failed("not_sent")` — earlier successes must never
    /// be dropped, or a replay would repeat the mutation.
    pub(crate) async fn run_batch<'a, Fut>(
        &'a self,
        ids: &'a [EntryId],
        mut send_chunk: impl FnMut(&'a [EntryId]) -> Fut,
    ) -> Result<Vec<BatchItemResult>, DomainError>
    where
        Fut: Future<Output = Result<Vec<BatchItemResult>, DomainError>> + Send + 'a,
    {
        let mut results = Vec::with_capacity(ids.len());
        let mut chunks = ids.chunks(WRITE_BATCH_IDS_MAX);
        while let Some(chunk) = chunks.next() {
            let (chunk_results, stop) = match send_chunk(chunk).await {
                Ok(chunk_results) => {
                    let ambiguous = chunk_results.iter().any(|item| {
                        item.outcome == MutationOutcome::Unknown
                            || mypikpak_core::transfers::is_quota_code(item.code.as_deref())
                    });
                    (chunk_results, ambiguous)
                }
                Err(DomainError::MutationUnknown) => {
                    (chunk.iter().map(unknown_item).collect(), true)
                }
                Err(error) if results.is_empty() => return Err(error),
                Err(error) => (
                    chunk
                        .iter()
                        .map(|id| failed_item(id, definite_error_code(error)))
                        .collect(),
                    true,
                ),
            };
            results.extend(chunk_results);
            if stop {
                for rest in chunks {
                    results.extend(rest.iter().map(|id| failed_item(id, "not_sent")));
                }
                break;
            }
        }
        Ok(results)
    }

    /// One async-write chunk: submit, take the `task_id`, poll to the terminal
    /// phase (PV-08) and map it onto per-item results.
    pub(crate) async fn run_task_batch<'a>(
        &'a self,
        ids: &'a [EntryId],
        method: &'a str,
        path: &'a str,
        query: &'a [(String, String)],
        body: &'a (dyn Fn(Vec<String>) -> Value + Send + Sync),
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        self.run_batch(ids, |chunk| async move {
            let request = request(method, path, query.to_vec(), Some(body(string_ids(chunk))));
            // Definite errors abort; `MutationUnknown` is settled
            // chunk-wise by `run_batch` (ambiguous, chunks not replayed).
            let response = self.send_write(request).await?;
            let Some(id) = response
                .body
                .get("task_id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
            else {
                return Ok(chunk.iter().map(unknown_item).collect());
            };
            Ok(match wait_for_task(self, id).await {
                TaskOutcome::Completed => chunk.iter().map(succeeded_item).collect(),
                // SPC-B01/B03: a quota refusal proves nothing of the chunk was
                // written, so every item is a definite failure and `run_batch`
                // leaves the remaining chunks unsent.
                TaskOutcome::Failed { error: Some(error) } => chunk
                    .iter()
                    .map(|id| failed_item(id, definite_error_code(error)))
                    .collect(),
                // PV-15: the server gives no per-item results for a failed
                // task; only a single-id batch may be reported Failed.
                TaskOutcome::Failed { error: None } if chunk.len() == 1 => {
                    vec![failed_item(&chunk[0], crate::ops::cloud::TASK_ERROR_CODE)]
                }
                TaskOutcome::RateLimited(hint) => {
                    let code = hint.map_or_else(
                        || "rate_limited".to_owned(),
                        |ms| format!("rate_limited:{ms}"),
                    );
                    chunk
                        .iter()
                        .map(|id| {
                            let mut item = unknown_item(id);
                            item.code = Some(code.clone());
                            item
                        })
                        .collect()
                }
                TaskOutcome::Failed { .. } | TaskOutcome::TimedOut => {
                    chunk.iter().map(unknown_item).collect()
                }
            })
        })
        .await
    }
}

/// Judges one answer of a read, or its absence; false ends the read.
pub(crate) trait ReadWatch: Sync {
    fn may_send(&self) -> Result<(), DomainError>;
    fn saw(&self, answer: Option<&ApiResponse>) -> Result<bool, DomainError>;
}

fn bound_read_hint(body: &mut Value) {
    if let Some(hint) = body.get_mut(RETRY_AFTER_MS_FIELD)
        && let Some(ms) = hint.as_u64()
    {
        *hint = Value::from(ms.min(crate::transport::tuning::READ_RETRY_AFTER_MAX_MS));
    }
}

/// DIAG-2: the redacted timing record of one `read_detailed` call; the line is
/// written to `api_diag` when the call returns, on every exit path.
struct ReadDiag {
    method: String,
    path: String,
    started: std::time::Instant,
    attempts: u8,
    backoff_ms: u64,
    /// `None` while no response has arrived, so the line says `neterr`.
    status: Option<u16>,
    /// LIB-R1-3: the failed answer's PikPak `error` code, when the body had one.
    server_code: Option<String>,
    /// FB-24: the failed answer's numeric `error_code` (not sensitive), kept
    /// so a future live response can be read from the log.
    server_error_code: Option<i64>,
}

impl ReadDiag {
    fn new(request: &ApiRequest) -> Self {
        Self {
            method: request.method.clone(),
            path: request.path.clone(),
            started: crate::platform::clock::monotonic_now(),
            attempts: 0,
            backoff_ms: 0,
            status: None,
            server_code: None,
            server_error_code: None,
        }
    }

    /// Awaits one retry sleep, billing its wall time to `backoff_ms`.
    async fn timed(&mut self, wait: impl Future) {
        let started = crate::platform::clock::monotonic_now();
        wait.await;
        self.backoff_ms = self
            .backoff_ms
            .saturating_add(started.elapsed().as_millis() as u64);
    }
}

impl Drop for ReadDiag {
    fn drop(&mut self) {
        let mut line = format!(
            "api method={} path={} status={} attempts={} backoff_ms={} elapsed_ms={}",
            self.method,
            self.path,
            self.status.map_or("neterr".to_owned(), |s| s.to_string()),
            self.attempts,
            self.backoff_ms,
            self.started.elapsed().as_millis(),
        );
        if let Some(code) = &self.server_code {
            line.push_str(&format!(
                " server_code={}",
                crate::api_diag::safe_server_code(code)
            ));
        }
        if let Some(code) = self.server_error_code {
            line.push_str(&format!(" server_error_code={code}"));
        }
        crate::api_diag::record(line);
    }
}

fn jittered_delay(delay_ms: u64, attempt: u8) -> u64 {
    // Spread retries deterministically without shared RNG state or a dependency.
    let spread = delay_ms / 5;
    let sequence = RETRY_JITTER_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mixed = sequence
        .wrapping_add(u64::from(attempt))
        .wrapping_mul(0x9E37_79B9_7F4A_7C15);
    delay_ms
        .saturating_sub(spread)
        .saturating_add(mixed % (spread + 1))
}

#[cfg(test)]
mod ba18_tests {
    use super::*;
    use crate::transport::{TransportError, TransportFuture};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Unserializable;
    impl Serialize for Unserializable {
        fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("unserializable"))
        }
    }

    #[test]
    fn filter_serialization_error_is_typed() {
        assert_eq!(
            serialize_filters(&Unserializable),
            Err(DomainError::DriveInvalidResponse)
        );
        assert_eq!(
            filters(Some(false), Some(DriveFacet::Starred), None),
            Ok("{\"trashed\":{\"eq\":false},\"phase\":{\"eq\":\"PHASE_TYPE_COMPLETE\"},\"system_tag\":{\"in\":\"STAR\"}}"
                .to_owned())
        );
    }

    struct CaptchaProseTransport;
    impl ApiTransport for CaptchaProseTransport {
        fn send<'a>(&'a self, _request: ApiRequest) -> TransportFuture<'a> {
            Box::pin(async move {
                Ok(ApiResponse {
                    status: 200,
                    body: json!({
                        "ok": true,
                        "data": {"message": "captcha solved", "detail": "captcha verified"}
                    }),
                })
            })
        }
    }

    #[tokio::test]
    async fn write_200_with_captcha_prose_succeeds() {
        let client = Client::new(CaptchaProseTransport);
        let response = match client
            .send_write_detailed(request("POST", "/drive/v1/files", vec![], None))
            .await
        {
            Ok(response) => response,
            Err(failure) => {
                panic!(
                    "200 write with captcha prose must succeed: {:?}",
                    failure.error
                )
            }
        };
        assert_eq!(response.status, 200);
    }

    struct RetryTransport(AtomicUsize);
    impl ApiTransport for RetryTransport {
        fn send<'a>(&'a self, _request: ApiRequest) -> TransportFuture<'a> {
            Box::pin(async move {
                if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                    Err(TransportError)
                } else {
                    Ok(ApiResponse {
                        status: 200,
                        body: Value::Null,
                    })
                }
            })
        }
    }

    struct NoWait;
    impl Sleeper for NoWait {
        fn sleep<'a>(
            &'a self,
            _millis: u64,
        ) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            Box::pin(async {})
        }
    }

    #[tokio::test]
    async fn read_detailed_retries_transport_error() {
        let transport = RetryTransport(AtomicUsize::new(0));
        let client = Client::with_sleeper(transport, NoWait);
        let response = client
            .read_detailed(request("GET", "/read", vec![], None), None)
            .await
            .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(client.transport.0.load(Ordering::SeqCst), 2);
    }
}

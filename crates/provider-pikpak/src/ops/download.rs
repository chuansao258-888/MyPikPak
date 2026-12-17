use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use mypikpak_core::transfers::ports::{Clock, TransferFuture, TransferRemote};
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
    transfers::{
        ChunkFuture, ChunkSource, DownloadSource, DownloadSourceKind, DownloadSourceToken,
        DownloadStream, FolderItem, FolderPage,
    },
};

use crate::ops::client::{Client, filters, request};
use crate::ops::upload::session::{DOWNLOAD_HANDLE_CAP, insert_bounded};
use crate::transport::{
    ApiTransport, ContentBody, ContentTransport, HandleSource, SecretText, Sleeper, TokioSleeper,
};
use crate::wire::links::{self, DownloadWire};
use crate::wire::{decode_entry, decode_file};

/// PV-19: missing `expire` means a registered 10-minute default.
const LINK_DEFAULT_TTL_MS: u64 = crate::transport::tuning::LINK_DEFAULT_TTL_MS;
/// DL-ENQ: folder expansion lists children 500 per page, the same page width
/// the browse continuation and the full scan already use against the live
/// service (PV-06 records the official directory page at 100; this is a
/// deliberate request-count choice, not a protocol difference).
const FOLDER_CHILD_PAGE_SIZE: u32 = mypikpak_domain::limits::API_PAGE_SCAN_ITEMS;

/// PV-20 link statuses that mean the signed URL is no longer usable; the
/// handle is dropped and core re-resolves (`TransferSourceExpired`).
pub(crate) fn expired_status(status: u16) -> bool {
    matches!(status, 416 | 403 | 404 | 410)
}

/// PV-20/PV-28 wire shape of `Content-Range`: `bytes <first>-<last>/<total>`.
/// Pure parsing, no request rules: the caller decides what the numbers mean.
pub(crate) fn parse_content_range(header: Option<&str>) -> Option<(u64, u64, u64)> {
    let rest = header?.strip_prefix("bytes ")?;
    let (window, total) = rest.split_once('/')?;
    let (first, last) = window.split_once('-')?;
    Some((
        first.parse::<u64>().ok()?,
        last.parse::<u64>().ok()?,
        total.parse::<u64>().ok()?,
    ))
}

struct DownloadHandle {
    url: SecretText,
    identity: String,
    size: Option<u64>,
}

type HandleMap = Mutex<(HashMap<String, DownloadHandle>, VecDeque<String>)>;

pub struct PikPakDownload<T: ApiTransport, CT: ContentTransport + ?Sized, S: Sleeper = TokioSleeper>
{
    client: Client<T, S>,
    content: Arc<CT>,
    clock: Arc<dyn Clock>,
    handles: Arc<HandleMap>,
    handle_source: HandleSource,
}

impl<T: ApiTransport, CT: ContentTransport + ?Sized> PikPakDownload<T, CT, TokioSleeper> {
    pub fn new(
        transport: T,
        content: Arc<CT>,
        clock: Arc<dyn Clock>,
        handle_source: HandleSource,
    ) -> Self {
        Self::with_sleeper(transport, content, clock, handle_source, TokioSleeper)
    }
}

impl<T: ApiTransport, CT: ContentTransport + ?Sized, S: Sleeper> PikPakDownload<T, CT, S> {
    pub fn with_sleeper(
        transport: T,
        content: Arc<CT>,
        clock: Arc<dyn Clock>,
        handle_source: HandleSource,
        sleeper: S,
    ) -> Self {
        Self {
            client: Client::with_sleeper(transport, sleeper),
            content,
            clock,
            handles: Arc::new(Mutex::new((HashMap::new(), VecDeque::new()))),
            handle_source,
        }
    }

    pub fn handle_count(&self) -> usize {
        self.handles.lock().unwrap().0.len()
    }

    fn take_handle(&self, token: &str) -> Option<(SecretText, String, Option<u64>)> {
        let handles = self.handles.lock().unwrap();
        handles
            .0
            .get(token)
            .map(|handle| (handle.url.clone(), handle.identity.clone(), handle.size))
    }

    fn drop_handle(&self, token: &str) {
        let mut handles = self.handles.lock().unwrap();
        handles.0.remove(token);
        handles.1.retain(|known| known != token);
    }

    fn register_handle(
        &self,
        url: SecretText,
        identity: String,
        size: Option<u64>,
    ) -> Result<DownloadSourceToken, DomainError> {
        // PV-19: the token handed to core is a random in-memory handle;
        // it contains no link material.
        let handle = (self.handle_source)().ok_or(DomainError::OutcomeUnknown)?;
        let mut handles = self.handles.lock().unwrap();
        let (map, order) = &mut *handles;
        insert_bounded(
            map,
            order,
            DOWNLOAD_HANDLE_CAP,
            handle.clone(),
            DownloadHandle {
                url,
                identity,
                size,
            },
        );
        Ok(DownloadSourceToken(handle))
    }
}

/// PV-19 identity rule: `gcid` (or `hash`) plus size; when neither
/// content id is present, `id + size + modified_time`. One format for both
/// the PV-19 detail answer (TRN-01) and the DRV-01 listing row (TRF-D05),
/// so the two paths cannot drift.
fn identity_shape(
    content_id: Option<&str>,
    id: &str,
    size: Option<u64>,
    modified_at: Option<&str>,
) -> String {
    match content_id {
        Some(content_id) => format!("{}:{}", content_id, size.unwrap_or_default()),
        None => format!(
            "{}:{}:{}",
            id,
            size.unwrap_or_default(),
            modified_at.unwrap_or_default()
        ),
    }
}

fn identity_of(link: &DownloadWire) -> String {
    if link.folder {
        return format!("folder:{}", link.id);
    }
    identity_shape(
        link.content_id.as_deref(),
        &link.id,
        link.size,
        link.modified_time.as_deref(),
    )
}

/// TRF-D05: the same identity for a listing row, so folder enqueue never
/// resolves the children one by one. `None` for a folder row. The row is
/// decoded by the listing path (`u64_lenient` size, trimmed id), so when the
/// two shapes disagree the worker adopts the detail value at start with no
/// progress, which is the designed reconciliation.
pub(crate) fn identity_of_entry(entry: &DriveEntry) -> Option<String> {
    if entry.kind == EntryKind::Folder {
        return None;
    }
    Some(identity_shape(
        entry.content_hash.as_deref(),
        &entry.id.0,
        entry.size_bytes,
        entry.modified_at.as_deref(),
    ))
}

impl<T: ApiTransport, CT: ContentTransport + ?Sized, S: Sleeper> TransferRemote
    for PikPakDownload<T, CT, S>
{
    /// PV-19 / TRN-01: `GET /files/{id}?usage=ALL`.
    fn resolve_source<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
    ) -> TransferFuture<'a, DownloadSource> {
        Box::pin(async move {
            let mut resolve = request("GET", "/drive/v1/files", vec![], None);
            resolve.push_segment(&id.0);
            resolve.query.push(("usage".to_owned(), "ALL".to_owned()));
            let response = self.client.read(resolve).await?;
            let link = links::parse_download(&response.body)
                .map_err(|_| DomainError::DriveInvalidResponse)?;
            let now_ms = self.clock.now_ms();
            if link.folder {
                return Ok(DownloadSource {
                    kind: DownloadSourceKind::Folder,
                    name: link.name.clone(),
                    category: EntryCategory::Folder,
                    // PV-19: folders have no link handle.
                    token: None,
                    size_bytes: None,
                    identity: identity_of(&link),
                    expires_at_ms: now_ms + LINK_DEFAULT_TTL_MS,
                });
            }
            let entry = decode_entry(
                &decode_file(&response.body).map_err(|_| DomainError::DriveInvalidResponse)?,
            )
            .map_err(|_| DomainError::DriveInvalidResponse)?;
            // PV-19: `medias` (transcoded streams) are never a source; only
            // the octet-stream link or `web_content_link` may be used.
            let url = link
                .link_url
                .clone()
                .ok_or(DomainError::DriveInvalidResponse)?;
            // PV-20: https only, no userinfo in the link URL.
            if !links::is_downloadable(url.expose()) {
                return Err(DomainError::DriveInvalidResponse);
            }
            let identity = identity_of(&link);
            let size = entry.size_bytes;
            let token = self.register_handle(url, identity.clone(), size)?;
            // PV-29: `expire` is a unix-ms instant; the deadline lives on
            // the clock's `now_ms` base, never compared across bases.
            let expires_at_ms = match links::expire_ms(link.expire.as_deref()) {
                Some(expire_unix_ms) => {
                    now_ms + expire_unix_ms.saturating_sub(self.clock.unix_ms())
                }
                None => now_ms + LINK_DEFAULT_TTL_MS,
            };
            Ok(DownloadSource {
                kind: DownloadSourceKind::File,
                name: entry.name,
                category: entry.category,
                token: Some(token),
                size_bytes: size,
                identity,
                expires_at_ms,
            })
        })
    }

    /// PV-20 / TRN-02: ranged read through the injected content port.
    fn open_stream<'a>(
        &'a self,
        _account: &'a AccountScope,
        token: &'a DownloadSourceToken,
        offset: u64,
        max_len: u64,
    ) -> TransferFuture<'a, DownloadStream> {
        Box::pin(async move {
            let Some((url, identity, size)) = self.take_handle(&token.0) else {
                // Evicted or expired handles cannot be opened; core re-resolves.
                return Err(DomainError::TransferSourceExpired);
            };
            let response = match self.content.get_range(&url, offset, max_len).await {
                Ok(response) => response,
                Err(_) => return Err(DomainError::NetworkFailed),
            };
            if expired_status(response.status) {
                self.drop_handle(&token.0);
                return Err(DomainError::TransferSourceExpired);
            }
            match response.status {
                429 => Err(DomainError::RateLimited),
                206 => {
                    let (start, end, total) = check_content_range(
                        response.content_range.as_deref(),
                        offset,
                        max_len,
                        size,
                    )?;
                    Ok(DownloadStream {
                        start,
                        end,
                        total,
                        identity,
                        chunks: Box::new(StreamedChunks {
                            body: response.body,
                            position: start,
                            end,
                            failure: None,
                            done: false,
                        }),
                    })
                }
                200 => {
                    // PV-20/PV-28: a full-body answer is only usable at
                    // offset 0, judged by `content_length` alone.
                    if offset != 0 {
                        return Err(DomainError::TransferSourceMismatch);
                    }
                    let Some(total) = size else {
                        return Err(DomainError::TransferSourceMismatch);
                    };
                    if response.content_length != Some(total) {
                        return Err(DomainError::TransferSourceMismatch);
                    }
                    Ok(DownloadStream {
                        start: 0,
                        end: total,
                        total,
                        identity,
                        chunks: Box::new(StreamedChunks {
                            body: response.body,
                            position: 0,
                            end: total,
                            failure: None,
                            done: false,
                        }),
                    })
                }
                // PV-20: remaining 5xx and any other unusable status are
                // transient network failures; the link is not burned.
                _ => Err(DomainError::NetworkFailed),
            }
        })
    }

    /// PV-06 directory listing, reused for folder downloads.
    fn list_folder_children<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
        cursor: Option<&'a str>,
    ) -> TransferFuture<'a, FolderPage> {
        Box::pin(async move {
            let (files, next, _) = self
                .client
                .list_files(
                    &id.0,
                    FOLDER_CHILD_PAGE_SIZE,
                    filters(Some(false), None, None),
                    cursor,
                )
                .await?;
            let items = files
                .iter()
                .map(decode_entry)
                .collect::<Result<Vec<DriveEntry>, _>>()
                .map_err(|_| DomainError::DriveInvalidResponse)?;
            let items = items
                .into_iter()
                .map(|entry| FolderItem {
                    identity: identity_of_entry(&entry),
                    entry,
                })
                .collect();
            Ok(FolderPage {
                items,
                next_cursor: next,
            })
        })
    }
}

/// PV-20/PV-28: a 206 is accepted only when the `Content-Range` start
/// equals the requested offset, the total equals the resolved file size
/// and the promised end does not reach beyond `offset + max_len`.
fn check_content_range(
    header: Option<&str>,
    offset: u64,
    max_len: u64,
    size: Option<u64>,
) -> Result<(u64, u64, u64), DomainError> {
    let reject = || Err(DomainError::TransferSourceMismatch);
    let Some((first, last, total)) = parse_content_range(header) else {
        return reject();
    };
    if first != offset || last < first {
        return reject();
    }
    if Some(total) != size {
        return reject();
    }
    let mismatch = DomainError::TransferSourceMismatch;
    let end = last.checked_add(1).ok_or(mismatch)?;
    let window_end = offset.checked_add(max_len).ok_or(mismatch)?;
    if end > window_end {
        return reject();
    }
    Ok((first, end, total))
}

/// PV-28: lazy chunks over the streamed body. Nothing is buffered: each
/// read pulls at most what it delivers; a body that ends inside the
/// promised window is a mismatch at read time, and bytes past the window
/// are cut and reported on the next read. Dropping the stream abandons
/// further pulls.
struct StreamedChunks {
    body: Box<dyn ContentBody>,
    position: u64,
    end: u64,
    /// PV5-08: the sticky failure class; after one the stream is
    /// finished and further reads return the same error without
    /// pulling again.
    failure: Option<DomainError>,
    /// The promised window delivered and the boundary probe was clean.
    done: bool,
}

impl StreamedChunks {
    fn fail(&mut self, error: DomainError) -> DomainError {
        self.failure = Some(error);
        error
    }
}

impl ChunkSource for StreamedChunks {
    fn next_chunk(&mut self, max_len: u64) -> ChunkFuture<'_> {
        Box::pin(async move {
            if let Some(error) = self.failure {
                return Err(error);
            }
            if self.done {
                return Ok(None);
            }
            if self.position >= self.end {
                // Boundary probe: one byte answers whether the body ran
                // past the promised window.
                match self.body.next(1).await {
                    Err(_) => Err(self.fail(DomainError::NetworkFailed)),
                    Ok(Some(extra)) if !extra.is_empty() => {
                        // Overlong bodies stay a protocol mismatch (PV-28).
                        Err(self.fail(DomainError::TransferSourceMismatch))
                    }
                    _ => {
                        self.done = true;
                        Ok(None)
                    }
                }
            } else {
                let remaining = self.end - self.position;
                let want = usize::try_from(remaining.min(max_len.max(1))).unwrap_or(usize::MAX);
                match self.body.next(want).await {
                    Err(_) => Err(self.fail(DomainError::NetworkFailed)),
                    Ok(None) =>
                    // The body ended before the promised window (PV-28):
                    // the common cause is a lost connection, so this is
                    // the retryable class, never the terminal mismatch.
                    {
                        Err(self.fail(DomainError::NetworkFailed))
                    }
                    Ok(Some(bytes)) if bytes.is_empty() => {
                        Err(self.fail(DomainError::NetworkFailed))
                    }
                    Ok(Some(bytes)) => {
                        if bytes.len() as u64 > remaining {
                            // Cut to the promised window; the overrun
                            // is reported as the mismatch class.
                            self.position = self.end;
                            self.failure = Some(DomainError::TransferSourceMismatch);
                            return Ok(Some(bytes[..remaining as usize].to_vec()));
                        }
                        self.position += bytes.len() as u64;
                        Ok(Some(bytes.to_vec()))
                    }
                }
            }
        })
    }
}

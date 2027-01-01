//! SAI-R4: one file of a part from the first address that gives it, resumable,
//! kept as `.part` until its SHA-256 fits. Redirects are followed here, so that
//! only the hosts of the list are asked.

use super::{cancellable, hash::file_sha256};
use crate::limits::{
    SAI_FETCH_IDLE_TIMEOUT, SAI_FETCH_PROGRESS_INTERVAL, SAI_FETCH_REDIRECT_MAX, SAI_FETCH_RETRY,
};
use crate::platform::clock::monotonic_now;
use mypikpak_core::{
    playback::PinFuture,
    retry::{RetryFuture, RetryPolicy, TokioSleeper, run_retry},
};
use mypikpak_domain::{
    error::DomainError,
    http::{ErrorSignal, HttpClass, classify_http},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// One GET that follows no redirect. The wiring builds it on a client of the
/// app, so that the proxy of the user counts.
pub trait PartHttp: Send + Sync {
    /// `from` above 0 asks for `Range: bytes=<from>-`.
    fn get<'a>(
        &'a self,
        address: &'a str,
        from: u64,
    ) -> PinFuture<'a, Result<PartResponse, DomainError>>;
}

pub struct PartResponse {
    pub status: u16,
    pub location: Option<String>,
    pub content_range: Option<String>,
    pub body: Box<dyn PartBody>,
}

pub trait PartBody: Send {
    /// The next bytes, `None` at the end.
    fn next(&mut self) -> PinFuture<'_, Result<Option<Vec<u8>>, DomainError>>;
}

/// Bytes of the file that are on disk.
pub type OnProgress = Arc<dyn Fn(u64) + Send + Sync>;

#[derive(Clone, Copy)]
pub struct FetchRules {
    /// Whether a redirect may lead to this address.
    pub allowed: fn(&str) -> bool,
    /// Free bytes of the drive of a folder.
    pub free: fn(&Path) -> Option<u64>,
    pub retry: RetryPolicy,
}

impl Default for FetchRules {
    fn default() -> Self {
        Self {
            allowed: allowed_address,
            free: free_bytes,
            retry: SAI_FETCH_RETRY,
        }
    }
}

pub struct Wanted<'a> {
    /// Tried in this order, at every call from the first one.
    pub addresses: &'a [&'a str],
    pub size: u64,
    pub sha256: &'a str,
    pub destination: &'a Path,
}

/// HTTPS to the hosts that serve the parts.
pub fn allowed_address(address: &str) -> bool {
    let Some(rest) = address.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains(['@', ':', '\\']) {
        return false;
    }
    let host = authority.to_ascii_lowercase();
    ["huggingface.co", "github.com", "modelscope.cn"].contains(&host.as_str())
        || [".hf.co", ".githubusercontent.com", ".modelscope.cn"]
            .iter()
            .any(|suffix| host.ends_with(suffix))
}

// reuse-ignore: Queries disk capacity; opening a folder is unrelated.
pub fn free_bytes(folder: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    // The folder may not exist yet: its drive is the one of its first parent.
    let there = folder.ancestors().find(|path| path.is_dir())?;
    let wide: Vec<u16> = there.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: a terminated path and one output that lives through the call.
    let done = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (done != 0).then_some(free)
}

/// `destination` with `.part` added.
pub fn part_path(destination: &Path) -> PathBuf {
    let mut name = destination.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

fn length_of(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |meta| meta.len())
}

/// Returns when `destination` holds the file. Dropping the future keeps the
/// `.part` for the next call.
// reuse-ignore: Transfers one verified file; store download coordinates all parts.
pub async fn fetch(
    http: &Arc<dyn PartHttp>,
    rules: FetchRules,
    wanted: &Wanted<'_>,
    progress: OnProgress,
) -> Result<(), DomainError> {
    let destination = wanted.destination;
    let check = destination.to_path_buf();
    if cancellable(move |_| Ok(length_of(&check))).await? == wanted.size
        && file_sha256(destination.to_path_buf()).await? == wanted.sha256
    {
        return Ok(());
    }
    let part = part_path(destination);
    let folder = destination.parent().ok_or(DomainError::StorageFailed)?;
    let folder = folder.to_path_buf();
    let partial = part.clone();
    let (free, length) = cancellable(move |_| {
        Ok((
            (rules.free)(&folder).ok_or(DomainError::StorageFailed)?,
            length_of(&partial),
        ))
    })
    .await?;
    if free < wanted.size.saturating_sub(length) {
        return Err(DomainError::DriveSpaceFull);
    }
    // A file with another hash is thrown away and loaded once more.
    for _ in 0..2 {
        load(http, rules, wanted, &part, &progress).await?;
        if file_sha256(part.clone()).await? == wanted.sha256 {
            let from = part.clone();
            let to = destination.to_path_buf();
            return cancellable(move |_| {
                fs::rename(from, to).map_err(|_| DomainError::StorageFailed)
            })
            .await;
        }
        let path = part.clone();
        cancellable(move |_| fs::remove_file(path).map_err(|_| DomainError::StorageFailed)).await?;
    }
    Err(DomainError::FileFailed)
}

/// Fills `part` up to the wanted size.
async fn load(
    http: &Arc<dyn PartHttp>,
    rules: FetchRules,
    wanted: &Wanted<'_>,
    part: &Path,
    progress: &OnProgress,
) -> Result<(), DomainError> {
    let mut last = DomainError::NetworkFailed;
    for address in wanted.addresses {
        if !(rules.allowed)(address) {
            last = DomainError::InvalidInput;
            continue;
        }
        let mut transfer = Transfer {
            http: http.clone(),
            allowed: rules.allowed,
            address: (*address).to_owned(),
            part: part.to_path_buf(),
            size: wanted.size,
            progress: progress.clone(),
            pace: Pace::default(),
        };
        let tried = run_retry(
            &rules.retry,
            false,
            &TokioSleeper,
            &mut transfer,
            attempt,
            |failed: &Failed| failed.class,
        )
        .await;
        match tried {
            Ok(()) => return Ok(()),
            // The disk will not take the file from another address either.
            Err(failed) if failed.local => return Err(failed.error),
            Err(failed) => last = failed.error,
        }
    }
    Err(last)
}

struct Failed {
    class: HttpClass,
    error: DomainError,
    local: bool,
}

impl Failed {
    /// Worth another try of the same address.
    fn broken() -> Self {
        Self::answer(HttpClass::Retryable {
            retry_after_ms: None,
        })
    }

    fn answer(class: HttpClass) -> Self {
        Self {
            class,
            error: DomainError::NetworkFailed,
            local: false,
        }
    }

    fn disk() -> Self {
        Self {
            class: HttpClass::InvalidInput,
            error: DomainError::StorageFailed,
            local: true,
        }
    }
}

#[derive(Default)]
struct Pace(Option<Instant>);

impl Pace {
    fn due(&mut self, now: Instant, interval: Duration) -> bool {
        let due = self
            .0
            .is_none_or(|last| now.saturating_duration_since(last) >= interval);
        if due {
            self.0 = Some(now);
        }
        due
    }
}

struct Transfer {
    http: Arc<dyn PartHttp>,
    allowed: fn(&str) -> bool,
    address: String,
    part: PathBuf,
    size: u64,
    progress: OnProgress,
    pace: Pace,
}

fn attempt(transfer: &mut Transfer) -> RetryFuture<'_, (), Failed> {
    Box::pin(transfer.once())
}

/// A `Location` against the address that sent it.
fn resolved(from: &str, location: &str) -> Option<String> {
    if location.starts_with("https://") || location.starts_with("http://") {
        return Some(location.to_owned());
    }
    if !location.starts_with('/') || location.starts_with("//") {
        return None;
    }
    let (scheme, rest) = from.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    Some(format!("{scheme}://{authority}{location}"))
}

impl Transfer {
    // reuse-ignore: Part transfers use a distinct HTTP port and resume policy.
    async fn once(&mut self) -> Result<(), Failed> {
        let path = self.part.clone();
        let mut from = cancellable(move |_| Ok(length_of(&path)))
            .await
            .map_err(|_| Failed::disk())?;
        if from > self.size {
            let path = self.part.clone();
            cancellable(move |_| fs::remove_file(path).map_err(|_| DomainError::StorageFailed))
                .await
                .map_err(|_| Failed::disk())?;
            from = 0;
        }
        if from == self.size {
            return Ok(());
        }
        // Each try starts at the address of the list: a signed one expires.
        let mut address = self.address.clone();
        let mut redirects = 0;
        loop {
            let response = self
                .http
                .get(&address, from)
                .await
                .map_err(|_| Failed::broken())?;
            let signal = ErrorSignal {
                status: response.status,
                ..ErrorSignal::default()
            };
            match classify_http(&signal, false) {
                HttpClass::Redirect => {
                    redirects += 1;
                    address = response
                        .location
                        .as_deref()
                        .and_then(|location| resolved(&address, location))
                        .filter(|next| redirects <= SAI_FETCH_REDIRECT_MAX && (self.allowed)(next))
                        .ok_or_else(|| Failed::answer(HttpClass::InvalidInput))?;
                }
                HttpClass::PartialContent
                    if response
                        .content_range
                        .as_deref()
                        .is_some_and(|range| range.starts_with(&format!("bytes {from}-"))) =>
                {
                    return self.write(response.body, from).await;
                }
                // The server ignored the range: the whole file comes.
                HttpClass::Success => return self.write(response.body, 0).await,
                // Only 416 (Range Not Satisfiable) throws the part away; any other
                // refusal keeps it so the next address resumes from the same byte.
                HttpClass::RangeNotSatisfiable if from > 0 => {
                    let path = self.part.clone();
                    cancellable(move |_| {
                        fs::remove_file(path).map_err(|_| DomainError::StorageFailed)
                    })
                    .await
                    .map_err(|_| Failed::disk())?;
                    from = 0;
                }
                HttpClass::PartialContent => {
                    return Err(Failed::answer(HttpClass::InvalidInput));
                }
                class => return Err(Failed::answer(class)),
            }
        }
    }

    async fn write(&mut self, body: Box<dyn PartBody>, from: u64) -> Result<(), Failed> {
        self.write_with_timeout(body, from, SAI_FETCH_IDLE_TIMEOUT)
            .await
    }

    async fn write_with_timeout(
        &mut self,
        mut body: Box<dyn PartBody>,
        from: u64,
        idle: Duration,
    ) -> Result<(), Failed> {
        let path = self.part.clone();
        let file = cancellable(move |_| {
            fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(from > 0)
                .truncate(from == 0)
                .open(path)
                .map(|file| Arc::new(std::sync::Mutex::new(file)))
                .map_err(|_| DomainError::StorageFailed)
        })
        .await
        .map_err(|_| Failed::disk())?;
        let mut done = from;
        let mut deadline = tokio::time::Instant::from_std(monotonic_now() + idle);
        loop {
            let Some(bytes) = tokio::time::timeout_at(deadline, body.next())
                .await
                .map_err(|_| Failed::broken())?
                .map_err(|_| Failed::broken())?
            else {
                break;
            };
            if bytes.is_empty() {
                continue;
            }
            deadline = tokio::time::Instant::from_std(monotonic_now() + idle);
            done += bytes.len() as u64;
            if done > self.size {
                drop(file);
                let path = self.part.clone();
                cancellable(move |_| fs::remove_file(path).map_err(|_| DomainError::StorageFailed))
                    .await
                    .map_err(|_| Failed::disk())?;
                return Err(Failed::answer(HttpClass::InvalidInput));
            }
            let output = file.clone();
            cancellable(move |_| {
                use std::io::Write;
                mypikpak_core::sync::lock(&output)
                    .write_all(&bytes)
                    .map_err(|_| DomainError::StorageFailed)
            })
            .await
            .map_err(|_| Failed::disk())?;
            if self.pace.due(monotonic_now(), SAI_FETCH_PROGRESS_INTERVAL) {
                (self.progress)(done);
            }
        }
        if done < self.size {
            return Err(Failed::broken());
        }
        (self.progress)(done);
        Ok(())
    }
}

#[cfg(test)]
mod tests;

use futures_util::future::join_all;
use mypikpak_core::playback::ports::MediaBytes;
use mypikpak_domain::{drive::EntryId, error::DomainError};
use tokio::sync::OnceCell;

use super::download::{expired_status, parse_content_range};
use super::media_content::{ContentLink, PikPakMediaContent, Purpose, collect_body, sniff_mime};
use crate::transport::{ApiTransport, ContentTransport, SecretText, Sleeper};

/// Originals larger than 2 MiB are fetched as 4 parallel Range slices (I1-b).
pub(super) const PARALLEL_THRESHOLD_BYTES: u64 = crate::transport::tuning::PARALLEL_THRESHOLD_BYTES;
const PARALLEL_SLICES: u64 = 4;

enum SliceError {
    RangeUnsupported,
    Domain(DomainError),
}

#[derive(Clone, Copy)]
struct SliceSpec {
    offset: u64,
    len: u64,
    expected_total: u64,
    budget: u64,
}

fn split_ranges(total: u64, parts: u64) -> Vec<(u64, u64)> {
    let base = total / parts;
    let rem = total % parts;
    let mut out = Vec::with_capacity(parts as usize);
    let mut offset = 0;
    for i in 0..parts {
        let len = base + u64::from(i < rem);
        if len > 0 {
            out.push((offset, len));
            offset += len;
        }
    }
    out
}

async fn fetch_slice_once<CT: ContentTransport + ?Sized>(
    content: &CT,
    url: &SecretText,
    spec: SliceSpec,
) -> Result<Vec<u8>, SliceError> {
    let response = content
        .get_range(url, spec.offset, spec.len)
        .await
        .map_err(|_| SliceError::Domain(DomainError::NetworkFailed))?;
    if expired_status(response.status) {
        return Err(SliceError::Domain(DomainError::TransferSourceExpired));
    }
    if response.status == 200 {
        return Err(SliceError::RangeUnsupported);
    }
    if response.status != 206 {
        return Err(SliceError::Domain(DomainError::NetworkFailed));
    }
    let Some((first, last, total)) = parse_content_range(response.content_range.as_deref()) else {
        return Err(SliceError::Domain(DomainError::TransferSourceMismatch));
    };
    let expected_last = spec.offset + spec.len - 1;
    if first != spec.offset || last != expected_last || total != spec.expected_total {
        return Err(SliceError::Domain(DomainError::TransferSourceMismatch));
    }
    if total > spec.budget {
        return Err(SliceError::Domain(DomainError::SourceUnreadable));
    }
    if response
        .content_length
        .is_some_and(|length| length != spec.len)
    {
        return Err(SliceError::Domain(DomainError::TransferSourceMismatch));
    }
    collect_body(response.body, spec.len, spec.budget)
        .await
        .map_err(SliceError::Domain)
}

async fn fetch_slice_with_refresh<T: ApiTransport, CT: ContentTransport + ?Sized, S: Sleeper>(
    owner: &PikPakMediaContent<T, CT, S>,
    entry: &EntryId,
    initial_url: &SecretText,
    refresh_cell: &OnceCell<SecretText>,
    spec: SliceSpec,
) -> Result<Vec<u8>, SliceError> {
    match fetch_slice_once(owner.content_transport(), initial_url, spec).await {
        Err(SliceError::Domain(DomainError::TransferSourceExpired)) => {
            let refreshed = refresh_cell
                .get_or_try_init(|| async {
                    owner.resolve(entry, Purpose::Image).await.map(|l| l.url)
                })
                .await
                .map_err(SliceError::Domain)?;
            fetch_slice_once(owner.content_transport(), refreshed, spec).await
        }
        other => other,
    }
}

pub(super) async fn download_parallel<
    T: ApiTransport,
    CT: ContentTransport + ?Sized,
    S: Sleeper,
>(
    owner: &PikPakMediaContent<T, CT, S>,
    entry: &EntryId,
    link: ContentLink,
    expected_total: u64,
    budget: u64,
) -> Result<MediaBytes, DomainError> {
    if expected_total > budget {
        return Err(DomainError::SourceUnreadable);
    }
    let mut slices = split_ranges(expected_total, PARALLEL_SLICES).into_iter();
    let refresh_cell = OnceCell::new();
    // Probe the first range before starting any other body.  A server which
    // ignores Range returns a whole-body 200; falling back must not race that
    // answer against three body reads (PV-40).
    let Some((first_offset, first_len)) = slices.next() else {
        return Err(DomainError::SourceUnreadable);
    };
    let first_spec = SliceSpec {
        offset: first_offset,
        len: first_len,
        expected_total,
        budget,
    };
    let first = fetch_slice_with_refresh(owner, entry, &link.url, &refresh_cell, first_spec).await;
    let first = match first {
        Ok(bytes) => bytes,
        Err(SliceError::RangeUnsupported) => return owner.download_single(link, budget).await,
        Err(SliceError::Domain(err)) => return Err(err),
    };
    let results = join_all(slices.map(|(offset, len)| {
        let spec = SliceSpec {
            offset,
            len,
            expected_total,
            budget,
        };
        fetch_slice_with_refresh(owner, entry, &link.url, &refresh_cell, spec)
    }))
    .await;

    let mut first_domain_err: Option<DomainError> = None;
    let mut parts = Vec::with_capacity(PARALLEL_SLICES as usize);
    parts.push(first);
    for res in results {
        match res {
            Ok(bytes) => parts.push(bytes),
            Err(SliceError::RangeUnsupported) => {
                // The initial probe established Range support. A later 200 is
                // an inconsistent source, not a safe single-read fallback:
                // other slices may already have consumed bodies.
                first_domain_err.get_or_insert(DomainError::TransferSourceMismatch);
            }
            Err(SliceError::Domain(err)) => {
                if first_domain_err.is_none() {
                    first_domain_err = Some(err);
                }
            }
        }
    }
    if let Some(err) = first_domain_err {
        return Err(err);
    }

    let cap = usize::try_from(expected_total).map_err(|_| DomainError::SourceUnreadable)?;
    let mut assembled = Vec::with_capacity(cap);
    for part in parts {
        assembled.extend_from_slice(&part);
    }
    if assembled.len() as u64 != expected_total {
        return Err(DomainError::TransferSourceMismatch);
    }
    let mime = sniff_mime(&assembled)?;
    Ok(MediaBytes {
        bytes: assembled,
        mime,
    })
}

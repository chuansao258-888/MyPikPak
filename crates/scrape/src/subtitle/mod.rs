pub mod subtitlecat;
pub mod xunlei;

use mypikpak_core::library::ports::HttpResponse;
use mypikpak_domain::{error::DomainError, limits::SUBTITLE_MAX_BYTES};

/// SCRX-CR-5: a non-transient 4xx means "no result here"; errors and bodies
/// over the shared subtitle cap fail instead.
pub(super) fn download_body(response: HttpResponse) -> Result<Option<Vec<u8>>, DomainError> {
    if !crate::http::usable(response.status)? {
        return Ok(None);
    }
    if response.body.len() > SUBTITLE_MAX_BYTES {
        return Err(DomainError::DriveInvalidResponse);
    }
    Ok(Some(response.body))
}

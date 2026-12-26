//! The uploaded pictures of a maker's site: which address is a cover, and
//! whether the picture behind it can be used.
use crate::http::{allowed, photo_status};
use mypikpak_core::library::ports::*;
use mypikpak_domain::{error::DomainError, limits};
use reqwest::Url;

/// The two pictures a page has of its work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// `<number>-00.jpg`: the whole jacket.
    Jacket,
    /// `<number>.jpg`: the front only.
    Front,
}

/// `/wp-content/uploads/<year>/<month>/<file>` on the maker's own host, where the
/// file is exactly a number of the table, with or without `-00`.
fn upload(url: &str) -> Option<(String, Shape)> {
    let digits =
        |part: &str, len: usize| part.len() == len && part.bytes().all(|b| b.is_ascii_digit());
    if !allowed(Site::KnightsVisual, url) {
        return None;
    }
    let url = Url::parse(url).ok()?;
    let parts: Vec<&str> = url.path().split('/').collect();
    let ["", "wp-content", "uploads", year, month, file] = parts.as_slice() else {
        return None;
    };
    if !digits(year, 4) || !digits(month, 2) {
        return None;
    }
    let stem = file.strip_suffix(".jpg")?;
    let (number, shape) = match stem.strip_suffix("-00") {
        Some(number) => (number, Shape::Jacket),
        None => (stem, Shape::Front),
    };
    let known = super::has_maker(number) && !number.bytes().any(|b| b.is_ascii_uppercase());
    known.then(|| (number.to_owned(), shape))
}

/// The address of a cover on a maker's site, also for the write step.
pub(crate) fn is_picture(url: &str) -> bool {
    upload(url).is_some()
}

/// Whether `url` is this picture of exactly the work `number`.
pub(super) fn shows(url: &str, number: &str, shape: Shape) -> bool {
    upload(url).is_some_and(|found| found == (number.to_owned(), shape))
}

/// Asks for the picture: a JPEG that decodes and is high enough. A missing or
/// unusable one is `SourceUnreadable`.
pub(crate) async fn usable(http: &dyn ScrapeHttp, url: &str) -> Result<(), DomainError> {
    let response = super::ask(http, url).await?;
    photo_status(response.status)?;
    crate::image_decode::decode_jpeg(
        &response.body,
        limits::SCRAPE_IMAGE_MAX_SIDE,
        limits::SCRAPE_IMAGE_MAX_ALLOC_BYTES,
    )
    .filter(|img| img.height() >= limits::SCRAPE_MAKER_COVER_MIN_HEIGHT)
    .map(|_| ())
    .ok_or(DomainError::SourceUnreadable)
}

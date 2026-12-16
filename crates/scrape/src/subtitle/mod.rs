pub mod subtitlecat;
pub mod xunlei;

/// SCRX-CR-5: a non-transient 4xx means "this source has no result", so the
/// caller falls through to the next source. Only 429/5xx stay `Err`.
pub(super) fn no_result(status: u16) -> bool {
    (400..500).contains(&status) && status != 429
}

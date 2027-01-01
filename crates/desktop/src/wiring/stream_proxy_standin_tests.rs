use mypikpak_provider_pikpak::ContentFuture;

use super::*;

pub(crate) struct NoContent;
impl ContentTransport for NoContent {
    fn get_range<'a>(&'a self, _: &'a SecretText, _: u64, _: u64) -> ContentFuture<'a> {
        Box::pin(std::future::pending())
    }
}

struct EmptyBody;
impl ContentBody for EmptyBody {
    fn next<'a>(&'a mut self, _max_len: usize) -> mypikpak_provider_pikpak::ContentBodyFuture<'a> {
        Box::pin(async { Ok(None) })
    }
}

pub(super) struct ProbeContent;
impl ContentTransport for ProbeContent {
    fn get_range<'a>(&'a self, _: &'a SecretText, _: u64, _: u64) -> ContentFuture<'a> {
        Box::pin(async {
            Ok(mypikpak_provider_pikpak::ContentResponse {
                status: 206,
                content_range: Some("bytes 0-0/100".into()),
                content_length: Some(1),
                body: Box::new(EmptyBody),
            })
        })
    }
}

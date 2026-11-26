//! Test-only content-plane fakes for subtitle link reading (kept outside
//! `wiring/` because the static architecture gate forbids port impls there).

use std::sync::Mutex;

use mypikpak_provider_pikpak::{
    ContentBody, ContentBodyFuture, ContentFuture, ContentResponse, ContentTransport, SecretText,
};

struct Body(Vec<u8>);

impl ContentBody for Body {
    fn next(&mut self, max_len: usize) -> ContentBodyFuture<'_> {
        let take = self.0.len().min(max_len);
        let chunk: Vec<u8> = self.0.drain(..take).collect();
        Box::pin(async move { Ok((!chunk.is_empty()).then_some(chunk)) })
    }
}

pub(crate) struct Content {
    pub(crate) status: u16,
    pub(crate) declared: Option<u64>,
    pub(crate) bytes: Vec<u8>,
    pub(crate) windows: Mutex<Vec<(String, u64, u64)>>,
}

impl ContentTransport for Content {
    fn get_range<'a>(
        &'a self,
        url: &'a SecretText,
        offset: u64,
        max_len: u64,
    ) -> ContentFuture<'a> {
        self.windows
            .lock()
            .unwrap()
            .push((url.expose().to_owned(), offset, max_len));
        let response = ContentResponse {
            status: self.status,
            content_range: None,
            content_length: self.declared,
            body: Box::new(Body(self.bytes.clone())),
        };
        Box::pin(async move { Ok(response) })
    }
}

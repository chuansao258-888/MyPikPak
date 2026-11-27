use std::sync::{Arc, Mutex};

use mypikpak_domain::error::DomainError;
use mypikpak_provider_pikpak::{
    ContentBody, ContentBodyFuture, ContentFuture, ContentResponse, ContentTransport, SecretText,
};

use super::ContentLinkReader;
use crate::platform::server_subtitle::SubtitleLinkReader;

struct Body(Vec<u8>);

impl ContentBody for Body {
    fn next(&mut self, max_len: usize) -> ContentBodyFuture<'_> {
        let take = self.0.len().min(max_len);
        let chunk: Vec<u8> = self.0.drain(..take).collect();
        Box::pin(async move { Ok((!chunk.is_empty()).then_some(chunk).map(Into::into)) })
    }
}

struct Content {
    status: u16,
    declared: Option<u64>,
    bytes: Vec<u8>,
    windows: Mutex<Vec<(String, u64, u64)>>,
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

async fn read(status: u16, declared: Option<u64>, bytes: &[u8]) -> Result<Vec<u8>, DomainError> {
    let content = Arc::new(Content {
        status,
        declared,
        bytes: bytes.to_vec(),
        windows: Mutex::default(),
    });
    let result = ContentLinkReader(content.clone())
        .read("https://subtitle.invalid/a", 8)
        .await;
    assert_eq!(
        *content.windows.lock().unwrap(),
        vec![("https://subtitle.invalid/a".to_owned(), 0, 9)]
    );
    result
}

#[tokio::test]
async fn whole_and_partial_answers_return_the_body() {
    assert_eq!(read(200, Some(5), b"hello").await.unwrap(), b"hello");
    assert_eq!(read(206, None, b"12345678").await.unwrap(), b"12345678");
}

#[tokio::test]
async fn oversize_expired_truncated_and_server_errors_fail() {
    assert_eq!(
        read(206, None, b"123456789").await,
        Err(DomainError::SubtitleUnavailable)
    );
    assert_eq!(
        read(403, None, b"").await,
        Err(DomainError::SubtitleUnavailable)
    );
    assert_eq!(
        read(200, Some(7), b"hel").await,
        Err(DomainError::NetworkFailed)
    );
    assert_eq!(read(500, None, b"").await, Err(DomainError::NetworkFailed));
}

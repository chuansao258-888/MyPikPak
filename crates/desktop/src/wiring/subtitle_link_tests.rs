use std::sync::{Arc, Mutex};

use mypikpak_domain::error::DomainError;

use super::ContentLinkReader;
use crate::platform::server_subtitle::SubtitleLinkReader;
use crate::platform::subtitle_test_fakes::Content;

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

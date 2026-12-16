//! Adapts the provider's content plane to the platform subtitle download seam.

use std::sync::Arc;

use mypikpak_core::playback::PinFuture;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::http::{ErrorSignal, HttpClass, classify_http};
use mypikpak_provider_pikpak::{ContentTransport, SecretText};

use crate::platform::server_subtitle::SubtitleLinkReader;

pub(super) struct ContentLinkReader(pub(super) Arc<dyn ContentTransport>);

impl SubtitleLinkReader for ContentLinkReader {
    fn read<'a>(
        &'a self,
        url: &'a str,
        max_bytes: usize,
    ) -> PinFuture<'a, Result<Vec<u8>, DomainError>> {
        Box::pin(async move {
            let url = SecretText::new(url);
            // One byte past the budget makes an oversized body detectable.
            let window = (max_bytes as u64).saturating_add(1);
            let mut response = self
                .0
                .get_range(&url, 0, window)
                .await
                .map_err(|_| DomainError::NetworkFailed)?;
            let signal = ErrorSignal {
                status: response.status,
                ..ErrorSignal::default()
            };
            match classify_http(&signal, false) {
                HttpClass::Success | HttpClass::PartialContent => {}
                // An expired or rejected signature: a new match list is needed.
                HttpClass::PermissionDenied | HttpClass::NotFound => {
                    return Err(DomainError::SubtitleUnavailable);
                }
                _ => return Err(DomainError::NetworkFailed),
            }
            let mut bytes = Vec::new();
            while bytes.len() <= max_bytes {
                let want = max_bytes + 1 - bytes.len();
                match response.body.next(want).await {
                    Err(_) => return Err(DomainError::NetworkFailed),
                    Ok(None) => {
                        let truncated = response
                            .content_length
                            .is_some_and(|length| (bytes.len() as u64) < length);
                        return if truncated {
                            Err(DomainError::NetworkFailed)
                        } else {
                            Ok(bytes)
                        };
                    }
                    // A stalled empty chunk would otherwise spin forever.
                    Ok(Some(chunk)) if chunk.is_empty() => {
                        return Err(DomainError::NetworkFailed);
                    }
                    Ok(Some(chunk)) => bytes.extend_from_slice(&chunk),
                }
            }
            Err(DomainError::SubtitleUnavailable)
        })
    }
}

#[cfg(test)]
#[path = "subtitle_link_tests.rs"]
mod tests;

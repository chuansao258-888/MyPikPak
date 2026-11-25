use mypikpak_domain::{error::DomainError, playback::StreamGrant};

/// Debug-only fake media grant resolver used when `MYPIKPAK_FAKE_MEDIA_FILE`
/// is configured in desktop development wiring (M8-R82).
#[derive(Clone, Debug)]
pub struct FakeMediaResolver {
    media_file: String,
}

impl FakeMediaResolver {
    pub fn new(media_file: String) -> Self {
        Self { media_file }
    }

    pub fn resolve(&self, _account: &str, grant: &StreamGrant) -> Result<String, DomainError> {
        if grant.expose().is_empty() || self.media_file.trim().is_empty() {
            return Err(DomainError::SourceUnreadable);
        }
        Ok(self.media_file.clone())
    }
}

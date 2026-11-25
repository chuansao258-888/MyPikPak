use mypikpak_domain::{error::DomainError, settings::ClearCacheOutcome};

use super::SettingsService;

impl SettingsService {
    pub async fn clear_cache(
        &self,
        expected_session_id: &str,
    ) -> Result<ClearCacheOutcome, DomainError> {
        self.fence(expected_session_id)?;
        let Some(cache) = &self.search_cache else {
            return Err(DomainError::UnsupportedCapability);
        };
        let remaining_bytes = cache.clear_account(expected_session_id).await?;
        Ok(ClearCacheOutcome {
            cleared: true,
            cache_bytes: remaining_bytes,
        })
    }
}

use mypikpak_domain::{error::DomainError, settings::UpdateCheckResult};

use super::{SettingsService, UPDATE_OPERATION};

impl SettingsService {
    pub async fn check_update(
        &self,
        expected_session_id: &str,
    ) -> Result<UpdateCheckResult, DomainError> {
        self.fence(expected_session_id)?;
        if self.capability.require_enabled(UPDATE_OPERATION).is_err() {
            return Ok(UpdateCheckResult::Unavailable);
        }
        let Some(feed) = &self.update_feed else {
            return Ok(UpdateCheckResult::Unavailable);
        };
        let result = feed.check(&self.build_info.version).await?;
        self.fence(expected_session_id)?;
        Ok(result)
    }
}

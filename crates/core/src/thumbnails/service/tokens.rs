use std::sync::atomic::Ordering;

use mypikpak_domain::{drive::EntryId, error::DomainError};

use super::{ThumbnailCancelToken, ThumbnailService};

impl ThumbnailService {
    pub fn cancel_entries(
        &self,
        expected_session_id: &str,
        entry_ids: &[EntryId],
    ) -> Result<(), DomainError> {
        let account_id =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(account.to_owned())
                })?;
        let mut active = crate::shared::sync::lock(&self.active_tokens);
        for entry_id in entry_ids {
            if let Some(tokens) = active.remove(&(account_id.clone(), entry_id.0.clone())) {
                for (_registration, token) in tokens {
                    token.cancel();
                }
            }
        }
        Ok(())
    }

    /// THC-B10: registers one in-flight request and returns its unique
    /// registration id, so a finished request removes exactly itself.
    pub(super) fn register_token(
        &self,
        account_id: &str,
        entry_id: &str,
        token: ThumbnailCancelToken,
    ) -> u64 {
        let registration = self.next_token_registration.fetch_add(1, Ordering::SeqCst);
        crate::shared::sync::lock(&self.active_tokens)
            .entry((account_id.to_owned(), entry_id.to_owned()))
            .or_default()
            .push((registration, token));
        registration
    }

    /// Number of still-registered (in-flight) requests for one cache key.
    #[doc(hidden)]
    pub fn active_token_registrations(&self, account_id: &str, entry_id: &str) -> usize {
        crate::shared::sync::lock(&self.active_tokens)
            .get(&(account_id.to_owned(), entry_id.to_owned()))
            .map_or(0, Vec::len)
    }
}

pub(super) struct TokenCleanup<'a> {
    pub(super) service: &'a ThumbnailService,
    pub(super) account_id: String,
    pub(super) entry_id: String,
    pub(super) registration: u64,
}

impl Drop for TokenCleanup<'_> {
    fn drop(&mut self) {
        // THC-B10: success, failure or cancel, the guard retires only its own
        // registration, never another request's cancel ability.
        let mut active = crate::shared::sync::lock(&self.service.active_tokens);
        let key = (self.account_id.clone(), self.entry_id.clone());
        if let Some(tokens) = active.get_mut(&key) {
            tokens.retain(|(registration, _)| *registration != self.registration);
            if tokens.is_empty() {
                active.remove(&key);
            }
        }
    }
}

use std::sync::Arc;

use mypikpak_domain::{
    account::{AccountIntegrations, AccountSecuritySummary},
    error::DomainError,
    settings::SecretText,
};

use crate::{capability::CapabilityService, session::SessionService};

use super::{SUMMARY_OPERATION, ports::AccountRemote};

pub struct AccountService {
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    remote: Option<Arc<dyn AccountRemote>>,
}

impl AccountService {
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        remote: Option<Arc<dyn AccountRemote>>,
    ) -> Self {
        Self {
            capability,
            session,
            remote,
        }
    }

    /// Returns the account security summary. When `account.summary.get` is
    /// disabled or no remote is wired, returns the session account label with
    /// `summary_available: false` and all optional fields `None` (never `0`).
    /// Raw phone/email values are masked here and never leave `core`.
    pub async fn get_security_summary(
        &self,
        expected_session_id: &str,
    ) -> Result<AccountSecuritySummary, DomainError> {
        if expected_session_id.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, scope, label) =
            self.session
                .with_committed_session(expected_session_id, None, |epoch, snapshot| {
                    Ok((
                        epoch,
                        snapshot.account_scope.clone(),
                        snapshot.account_label.clone(),
                    ))
                })?;

        let enabled = self.capability.require_enabled(SUMMARY_OPERATION).is_ok();
        let Some(remote) = self.remote.as_ref().filter(|_| enabled) else {
            return Ok(unavailable_summary(label));
        };

        self.session.wait_authenticated(expected_session_id).await?;
        let remote_summary = match remote.get_summary(&scope).await {
            Ok(summary) => summary,
            Err(DomainError::UnsupportedCapability) => {
                self.session.with_committed_session(
                    expected_session_id,
                    Some(epoch),
                    |_, snapshot| {
                        (snapshot.account_scope == scope)
                            .then_some(())
                            .ok_or(DomainError::SessionChanged)
                    },
                )?;
                return Ok(unavailable_summary(label));
            }
            Err(error) => return Err(error),
        };

        self.session
            .with_committed_session(expected_session_id, Some(epoch), |_, snapshot| {
                if snapshot.account_scope != scope {
                    return Err(DomainError::SessionChanged);
                }
                Ok(())
            })?;

        Ok(AccountSecuritySummary {
            account_label: label,
            tier_label: remote_summary.tier_label,
            password_set: remote_summary.password_set,
            phone_masked: remote_summary
                .raw_phone
                .as_ref()
                .and_then(mask_secret_phone),
            email_masked: remote_summary
                .raw_email
                .as_ref()
                .and_then(mask_secret_email),
            facebook_label: remote_summary.facebook_label,
            integrations: remote_summary.integrations,
            quota: remote_summary.quota,
            summary_available: true,
        })
    }
}

fn unavailable_summary(account_label: String) -> AccountSecuritySummary {
    AccountSecuritySummary {
        account_label,
        tier_label: None,
        password_set: None,
        phone_masked: None,
        email_masked: None,
        facebook_label: None,
        integrations: AccountIntegrations::default(),
        quota: None,
        summary_available: false,
    }
}

fn mask_secret_email(secret: &SecretText) -> Option<String> {
    mask_email(secret.expose())
}

fn mask_secret_phone(secret: &SecretText) -> Option<String> {
    mask_phone(secret.expose())
}

/// Masks an email address: keeps the first character and the `@domain`,
/// or fully masks anything too short (empty local, 1-char local, missing `@`,
/// or empty domain). Empty input returns `None`.
pub fn mask_email(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Some("***".to_owned());
    };
    if domain.is_empty() || domain.contains('@') {
        return Some("***".to_owned());
    }
    let mut chars = local.chars();
    let Some(first) = chars.next() else {
        return Some(format!("***@{domain}"));
    };
    if chars.next().is_none() {
        return Some(format!("***@{domain}"));
    }
    Some(format!("{first}***@{domain}"))
}

/// Masks a phone number: keeps only the last 2 digits; anything with 2 or
/// fewer digits is fully masked. Empty input returns `None`.
pub fn mask_phone(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let digits: Vec<char> = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() <= 2 {
        return Some("***".to_owned());
    }
    let last_two: String = digits[digits.len() - 2..].iter().collect();
    Some(format!("***{last_two}"))
}

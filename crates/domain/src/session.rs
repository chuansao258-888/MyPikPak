use std::fmt;

use crate::error::DomainError;
use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum OAuthProvider {
    Google,
    Facebook,
    Apple,
}

impl OAuthProvider {
    pub fn provider_id(self) -> &'static str {
        match self {
            Self::Google => "google.com",
            Self::Facebook => "facebook.v2.com",
            Self::Apple => "apple.com",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum LoginMethod {
    Provider(OAuthProvider),
    Password { username: String, password: String },
    PhoneCode { phone: String },
    QrCode,
}

impl fmt::Debug for LoginMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Provider(provider) => f.debug_tuple("Provider").field(provider).finish(),
            Self::Password { username, .. } => f
                .debug_struct("Password")
                .field("username", username)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::PhoneCode { phone } => f.debug_struct("PhoneCode").field("phone", phone).finish(),
            Self::QrCode => f.write_str("QrCode"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttemptId(pub String);

pub type AccountScope = String;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SessionPhase {
    #[default]
    SignedOut,
    Launching,
    WaitingBrowser,
    WaitingCode,
    WaitingScan,
    Verifying,
    Restoring,
    Authenticated,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionSnapshot {
    pub session_id: String,
    pub account_scope: AccountScope,
    pub account_label: String,
}

#[derive(Clone, Debug)]
pub enum LoginAttemptOutcome {
    Authenticated(SessionSnapshot),
    Failed(DomainError),
}

// Serialized only by the Windows credential adapter before passing it to CredWriteW.
#[derive(Clone, Deserialize, Serialize)]
pub struct CredentialRecord {
    pub account_scope: AccountScope,
    pub account_label: String,
    pub access_token: String,
    pub refresh_token: String,
}

impl fmt::Debug for CredentialRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CredentialRecord([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lgn01_method_debug_redacts_secrets() {
        let password = LoginMethod::Password {
            username: "someone@example.invalid".into(),
            password: "SENTINEL-PASSWORD".into(),
        };
        let rendered = format!("{password:?}");
        assert!(rendered.contains("someone@example.invalid"));
        assert!(!rendered.contains("SENTINEL-PASSWORD"));
        assert!(rendered.contains("[REDACTED]"));

        // The phone-code method only carries the number; codes never enter it.
        let phone = LoginMethod::PhoneCode {
            phone: "+1005550100".into(),
        };
        assert_eq!(
            format!("{phone:?}"),
            r#"PhoneCode { phone: "+1005550100" }"#
        );

        assert_eq!(format!("{:?}", LoginMethod::QrCode), "QrCode");
        assert_eq!(
            format!("{:?}", LoginMethod::Provider(OAuthProvider::Facebook)),
            "Provider(Facebook)"
        );
        // Credentials never surface through their own Debug either.
        let record = CredentialRecord {
            account_scope: "user-1".into(),
            account_label: "Me".into(),
            access_token: "SENTINEL-ACCESS".into(),
            refresh_token: "SENTINEL-REFRESH".into(),
        };
        assert_eq!(format!("{record:?}"), "CredentialRecord([REDACTED])");
    }
}

use std::fmt;

use crate::error::DomainError;
use serde::{Deserialize, Serialize};
use specta::Type;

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

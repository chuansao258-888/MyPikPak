use serde::{Deserialize, Serialize};

/// CLI-R11: the codes are stable, scripts read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlErrorCode {
    Failed,
    /// CLI-R12: nobody knows whether the command took effect.
    OutcomeUnknown,
    /// CLI-R14: a name is taken in the target and nothing was uploaded.
    NameConflict,
    Usage,
    /// The app does not know this request.
    UnknownRequest,
    NotLoggedIn,
    CaptchaRequired,
    NotFound,
    AmbiguousPath,
    CliDisabled,
    ConfirmationRequired,
    DriveSpaceFull,
    /// The transfer allowance or the number of tasks for today is used up.
    QuotaReached,
    NetworkFailed,
    /// PikPak refused or gave an answer that makes no sense.
    ProviderFailed,
    AppUnreachable,
    VersionMismatch,
    /// Too many connections at once.
    Busy,
    /// `--wait` ran out of time, the work goes on.
    WaitTimeout,
    PartFailed,
}

impl ControlErrorCode {
    /// The exit code of the client (CLI-R11); 0 is success.
    // reuse-ignore: process exit code of a ControlErrorCode; control_error_code_label is the log word of the same code
    pub const fn exit_code(self) -> u8 {
        match self {
            Self::Failed | Self::OutcomeUnknown | Self::NameConflict => 1,
            Self::Usage | Self::UnknownRequest => 2,
            Self::NotLoggedIn | Self::CaptchaRequired => 3,
            Self::NotFound | Self::AmbiguousPath => 4,
            Self::CliDisabled | Self::ConfirmationRequired => 5,
            Self::DriveSpaceFull | Self::QuotaReached => 6,
            Self::NetworkFailed | Self::ProviderFailed => 7,
            Self::AppUnreachable | Self::VersionMismatch | Self::Busy => 8,
            Self::WaitTimeout => 9,
            Self::PartFailed => 10,
        }
    }

    /// The same command can work a moment later without any change.
    const fn retryable(self) -> bool {
        matches!(self, Self::NetworkFailed | Self::Busy)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlError {
    pub code: ControlErrorCode,
    pub message: String,
    /// What the user can do now.
    pub hint: String,
    pub retryable: bool,
    /// What the error is about: the ids behind an ambiguous path, the names that
    /// are taken, the items that failed, the receipt of an unknown outcome.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
}

impl ControlError {
    pub fn new(
        code: ControlErrorCode,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            hint: hint.into(),
            retryable: code.retryable(),
            details: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_r11_codes_and_exit_codes_are_the_documented_ones() {
        use ControlErrorCode::*;
        for (code, name, exit) in [
            (Failed, "failed", 1),
            (OutcomeUnknown, "outcome_unknown", 1),
            (NameConflict, "name_conflict", 1),
            (Usage, "usage", 2),
            (UnknownRequest, "unknown_request", 2),
            (NotLoggedIn, "not_logged_in", 3),
            (CaptchaRequired, "captcha_required", 3),
            (NotFound, "not_found", 4),
            (AmbiguousPath, "ambiguous_path", 4),
            (CliDisabled, "cli_disabled", 5),
            (ConfirmationRequired, "confirmation_required", 5),
            (DriveSpaceFull, "drive_space_full", 6),
            (QuotaReached, "quota_reached", 6),
            (NetworkFailed, "network_failed", 7),
            (ProviderFailed, "provider_failed", 7),
            (AppUnreachable, "app_unreachable", 8),
            (VersionMismatch, "version_mismatch", 8),
            (Busy, "busy", 8),
            (WaitTimeout, "wait_timeout", 9),
            (PartFailed, "part_failed", 10),
        ] {
            assert_eq!(serde_json::to_value(code).unwrap(), name);
            assert_eq!(
                serde_json::from_value::<ControlErrorCode>(name.into()).unwrap(),
                code
            );
            assert_eq!(code.exit_code(), exit, "{name}");
        }
    }

    #[test]
    fn cli_r11_an_error_has_the_documented_form() {
        let error = ControlError::new(ControlErrorCode::Busy, "Too many commands.", "Try again.");
        assert_eq!(
            serde_json::to_string(&error).unwrap(),
            r#"{"code":"busy","message":"Too many commands.","hint":"Try again.","retryable":true}"#
        );
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloudScenario {
    #[default]
    Normal,
    RejectLines,
    CreateLostReceipt,
    ReconcileConfirmed,
    ReconcileUnknown,
    ReconcileFailed,
    ActiveDisappearsCompleted,
    ActiveDisappearsUnknown,
    ListDuplicateToken,
    ListCircularToken,
    RemoveRejected,
    /// CLIP-3b: the create reply carries the preview metadata the real
    /// `CLD-01` answers with, including a signed thumbnail link.
    CreatePreview,
}

impl CloudScenario {
    pub fn parse(value: &str) -> Self {
        match value {
            "reject-lines" => Self::RejectLines,
            "create-lost-receipt" => Self::CreateLostReceipt,
            "reconcile-confirmed" => Self::ReconcileConfirmed,
            "reconcile-unknown" => Self::ReconcileUnknown,
            "reconcile-failed" => Self::ReconcileFailed,
            "active-disappears-completed" => Self::ActiveDisappearsCompleted,
            "active-disappears-unknown" => Self::ActiveDisappearsUnknown,
            "list-duplicate-token" => Self::ListDuplicateToken,
            "list-circular-token" => Self::ListCircularToken,
            "remove-rejected" => Self::RemoveRejected,
            "create-preview" => Self::CreatePreview,
            _ => Self::Normal,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::RejectLines => "reject-lines",
            Self::CreateLostReceipt => "create-lost-receipt",
            Self::ReconcileConfirmed => "reconcile-confirmed",
            Self::ReconcileUnknown => "reconcile-unknown",
            Self::ReconcileFailed => "reconcile-failed",
            Self::ActiveDisappearsCompleted => "active-disappears-completed",
            Self::ActiveDisappearsUnknown => "active-disappears-unknown",
            Self::ListDuplicateToken => "list-duplicate-token",
            Self::ListCircularToken => "list-circular-token",
            Self::RemoveRejected => "remove-rejected",
            Self::CreatePreview => "create-preview",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArchiveScenario {
    #[default]
    ZipPlain,
    ZipEncrypted,
    WrongPassword,
    TimeoutBeforeExtractId,
    ExtractCompleted,
    ExtractCorrupted,
    UnsupportedFormat,
}

impl ArchiveScenario {
    pub fn parse(value: &str) -> Self {
        match value {
            "zip-encrypted" => Self::ZipEncrypted,
            "wrong-password" => Self::WrongPassword,
            "timeout-before-extract-id" => Self::TimeoutBeforeExtractId,
            "extract-completed" => Self::ExtractCompleted,
            "extract-corrupted" => Self::ExtractCorrupted,
            "unsupported-format" => Self::UnsupportedFormat,
            _ => Self::ZipPlain,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ZipPlain => "zip-plain",
            Self::ZipEncrypted => "zip-encrypted",
            Self::WrongPassword => "wrong-password",
            Self::TimeoutBeforeExtractId => "timeout-before-extract-id",
            Self::ExtractCompleted => "extract-completed",
            Self::ExtractCorrupted => "extract-corrupted",
            Self::UnsupportedFormat => "unsupported-format",
        }
    }
}

use serde::Serialize;
use specta::Type;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RetryPolicy {
    None,
    Manual,
    Reconcile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainError {
    UnsupportedCapability,
    IdentityUnavailable,
    AppleWebConfigUnavailable,
    PermissionDenied,
    InvalidInput,
    InvalidCursor,
    SessionChanged,
    StaleSession,
    RequestConflict,
    UndoUnfinished,
    OrganizeTooManyFailures,
    LaunchFailed,
    AuthDenied,
    AuthExpired,
    PhoneNotRegistered,
    CaptchaCancelled,
    NetworkFailed,
    ScrapeSourceUnavailable,
    ScrapeLoginRequired,
    ScrapeCheckRequired,
    StorageFailed,
    Cancelled,
    DriveNotFound,
    DriveTimeout,
    DriveInvalidResponse,
    DrivePaginationLimit,
    DestinationUnavailable,
    FileFailed,
    RateLimited,
    /// LIB-B45: the server named how long to wait (Retry-After, ms).
    RateLimitedFor(u64),
    TransferNotFound,
    TransferSourceExpired,
    TransferSourceMismatch,
    TransferFolderLimit,
    MoveIntoSubtree,
    ConfirmationInvalidated,
    TrashNotFound,
    OperationNotFound,
    MutationUnknown,
    TrashScopeLimit,
    ShareNotFound,
    ShareRestoreOwn,
    PasscodeRequired,
    PasscodeInvalid,
    SourceChanged,
    SourceUnreadable,
    FileDialogUnavailable,
    CheckpointRejected,
    OutcomeUnknown,
    /// SPC-B01: the drive has no room left; nothing was written.
    DriveSpaceFull,
    /// SPC-B01: the month's or day's transfer allowance is spent.
    TrafficQuotaReached,
    /// SPC-B01: the server's per-day task count is spent.
    DailyTaskLimit,
    UploadLimitExceeded,
    TorrentInvalid,
    TorrentTooLarge,
    TaskNotFound,
    CloudInputInvalid,
    ArchivePasswordRequired,
    ArchivePasswordIncorrect,
    ArchiveUnsupported,
    ArchiveCorrupted,
    /// LC-131: the server is still preparing a freshly uploaded archive.
    ArchiveNotReady,
    CloudPollingUnavailable,
    PaginationLimit,
    TarNameInvalid,
    TarFolderEmpty,
    TarOperationNotFound,
    TarOperationNamespaceMismatch,
    SearchCursorExpired,
    NoDefaultApp,
    SubtitleUnavailable,
    PreviewUnsupported,
    PlaybackOpenTimeout,
}

impl DomainError {
    /// SPC-B01/B03: a quota refusal proves the server wrote nothing and would
    /// refuse the same request again, so a multi-request action stops here.
    // reuse-ignore: SPC-B01 predicate on the typed refusal; distinct from the code maps
    pub fn is_quota_refusal(self) -> bool {
        matches!(
            self,
            Self::DriveSpaceFull | Self::TrafficQuotaReached | Self::DailyTaskLimit
        )
    }
}

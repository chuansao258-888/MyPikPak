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
    PermissionDenied,
    InvalidInput,
    SessionChanged,
    RequestConflict,
    LaunchFailed,
    AuthDenied,
    AuthExpired,
    NetworkFailed,
    StorageFailed,
    Cancelled,
    DriveNotFound,
    DriveTimeout,
    DriveInvalidResponse,
    DrivePaginationLimit,
    DestinationUnavailable,
    FileFailed,
    RateLimited,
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
    PasscodeRequired,
    PasscodeInvalid,
    SourceChanged,
    SourceUnreadable,
    CheckpointRejected,
    OutcomeUnknown,
    UploadLimitExceeded,
    TaskNotFound,
    CloudInputInvalid,
    ArchivePasswordRequired,
    ArchivePasswordIncorrect,
    ArchiveUnsupported,
    ArchiveCorrupted,
    CloudPollingUnavailable,
    PaginationLimit,
}

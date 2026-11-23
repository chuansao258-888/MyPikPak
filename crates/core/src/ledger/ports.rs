use mypikpak_domain::{error::DomainError, transfers::OperationId};

use super::{IssueOutcome, OperationKind, Submission, SubmissionStatus};

pub trait SubmissionLedgerStore: Send + Sync {
    fn issue_operation(&self, submission: &Submission) -> Result<IssueOutcome, DomainError>;
    fn get_operation(
        &self,
        account: &str,
        id: &OperationId,
    ) -> Result<Option<Submission>, DomainError>;
    fn update_operation(
        &self,
        submission: &Submission,
        previous: SubmissionStatus,
        attempt: u64,
    ) -> Result<bool, DomainError>;
    fn list_unresolved(
        &self,
        account: &str,
        kind: OperationKind,
    ) -> Result<Vec<Submission>, DomainError>;
}

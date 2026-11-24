use super::*;

#[derive(Default)]
pub struct MemoryLedger {
    rows: Mutex<HashMap<(String, String), Submission>>,
}

impl MemoryLedger {
    pub fn row(&self, account: &str, operation: &str) -> Option<Submission> {
        self.rows
            .lock()
            .unwrap()
            .get(&(account.into(), operation.into()))
            .cloned()
    }

    pub fn rows(&self) -> Vec<Submission> {
        self.rows.lock().unwrap().values().cloned().collect()
    }

    pub fn put(&self, value: Submission) {
        self.rows
            .lock()
            .unwrap()
            .insert((value.account.clone(), value.operation_id.0.clone()), value);
    }
}

impl SubmissionLedgerStore for MemoryLedger {
    fn issue_operation(&self, value: &Submission) -> Result<IssueOutcome, DomainError> {
        let mut rows = self.rows.lock().unwrap();
        let key = (value.account.clone(), value.operation_id.0.clone());
        if let Some(existing) = rows.get(&key) {
            return Ok(if existing.same_intent(value) {
                IssueOutcome::Replayed(existing.clone())
            } else {
                IssueOutcome::Conflict
            });
        }
        rows.insert(key, value.clone());
        Ok(IssueOutcome::Inserted)
    }

    fn get_operation(
        &self,
        account: &str,
        id: &OperationId,
    ) -> Result<Option<Submission>, DomainError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .get(&(account.into(), id.0.clone()))
            .cloned())
    }

    fn update_operation(
        &self,
        value: &Submission,
        previous: SubmissionStatus,
        attempt: u64,
    ) -> Result<bool, DomainError> {
        use SubmissionStatus::{Confirmed, Failed, OutcomeUnknown, Pending};
        let valid = match (previous, value.status) {
            (Pending, Confirmed | Failed | OutcomeUnknown)
            | (OutcomeUnknown, Confirmed | Failed) => value.attempts == attempt,
            (Failed, Pending) | (Pending, Pending) => {
                value.kind == OperationKind::Upload && value.attempts == attempt.saturating_add(1)
            }
            _ => false,
        };
        if !valid {
            return Ok(false);
        }
        let mut rows = self.rows.lock().unwrap();
        let key = (value.account.clone(), value.operation_id.0.clone());
        let Some(current) = rows.get_mut(&key) else {
            return Ok(false);
        };
        if current.status != previous
            || current.attempts != attempt
            || current.kind != value.kind
            || current.request_id != value.request_id
            || current.key != value.key
            || current.digest != value.digest
        {
            return Ok(false);
        }
        *current = value.clone();
        Ok(true)
    }

    fn list_unresolved(
        &self,
        account: &str,
        kind: OperationKind,
    ) -> Result<Vec<Submission>, DomainError> {
        let mut rows: Vec<_> = self
            .rows
            .lock()
            .unwrap()
            .values()
            .filter(|row| {
                row.account == account
                    && row.kind == kind
                    && matches!(
                        row.status,
                        SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown
                    )
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            (a.created_at, &a.operation_id.0).cmp(&(b.created_at, &b.operation_id.0))
        });
        Ok(rows)
    }
}

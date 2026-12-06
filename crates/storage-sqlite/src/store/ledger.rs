use rusqlite::{Connection, OptionalExtension, Row, params};

use mypikpak_core::ledger::{
    IssueOutcome, OperationKind, Submission, SubmissionStatus, ports::SubmissionLedgerStore,
};
use mypikpak_core::transfers::ports::StorageError;
use mypikpak_domain::{error::DomainError, transfers::OperationId};

use super::SqliteTransferStore;

const LEDGER_FIELDS: &str = "account_scope, operation_id, kind, request_id, operation_key,
    request_digest, status, attempts, remote_ids, extract_id, created_at, updated_at";

pub(super) fn unsigned(row: &Row<'_>, index: usize) -> rusqlite::Result<u64> {
    u64::try_from(row.get::<_, i64>(index)?).map_err(|_| rusqlite::Error::InvalidQuery)
}

pub(super) fn signed(value: u64) -> Result<i64, StorageError> {
    i64::try_from(value).map_err(|_| StorageError::Failed)
}

fn kind_str(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Upload => "upload",
        OperationKind::Cloud => "cloud",
        OperationKind::Extract => "extract",
    }
}

fn status_str(status: SubmissionStatus) -> &'static str {
    match status {
        SubmissionStatus::Pending => "pending",
        SubmissionStatus::Confirmed => "confirmed",
        SubmissionStatus::OutcomeUnknown => "outcome_unknown",
        SubmissionStatus::Failed => "failed",
    }
}

fn read_ledger(row: &Row<'_>) -> rusqlite::Result<Submission> {
    let kind = match row.get::<_, String>(2)?.as_str() {
        "upload" => OperationKind::Upload,
        "cloud" => OperationKind::Cloud,
        "extract" => OperationKind::Extract,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let status = match row.get::<_, String>(6)?.as_str() {
        "pending" => SubmissionStatus::Pending,
        "confirmed" => SubmissionStatus::Confirmed,
        "outcome_unknown" => SubmissionStatus::OutcomeUnknown,
        "failed" => SubmissionStatus::Failed,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let remote_ids = row
        .get::<_, Option<String>>(8)?
        .map(|ids| Submission::decode_remote_ids(&ids).map_err(|_| rusqlite::Error::InvalidQuery))
        .transpose()?
        .unwrap_or_default();
    Ok(Submission {
        account: row.get(0)?,
        operation_id: OperationId(row.get(1)?),
        kind,
        request_id: row.get(3)?,
        key: row.get(4)?,
        digest: row.get(5)?,
        status,
        attempts: unsigned(row, 7)?,
        remote_ids,
        extract_id: row.get(9)?,
        created_at: unsigned(row, 10)?,
        updated_at: unsigned(row, 11)?,
    })
}

pub(super) fn get_ledger(
    conn: &Connection,
    account: &str,
    id: &OperationId,
) -> Result<Option<Submission>, StorageError> {
    conn.query_row(
        &format!(
            "SELECT {LEDGER_FIELDS} FROM cloud_operation_ledger
        WHERE account_scope = ?1 AND operation_id = ?2"
        ),
        params![account, id.0],
        read_ledger,
    )
    .optional()
    .map_err(|_| StorageError::Failed)
}

pub(super) fn issue_ledger(
    conn: &Connection,
    value: &Submission,
) -> Result<IssueOutcome, StorageError> {
    if let Some(existing) = get_ledger(conn, &value.account, &value.operation_id)? {
        return Ok(if existing.same_intent(value) {
            IssueOutcome::Replayed(existing)
        } else {
            IssueOutcome::Conflict
        });
    }
    // Cloud tar uses a fixed key.  A request id must never cross the tar/non-tar
    // namespace, while existing multi-line cloud submissions retain their keys.
    if value.kind == OperationKind::Cloud {
        let wants_tar = value.key.starts_with("tar:");
        let mixed: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM cloud_operation_ledger WHERE account_scope=?1 AND kind='cloud' AND request_id=?2 AND ((operation_key LIKE 'tar:%') <> ?3))", params![value.account, value.request_id, wants_tar], |row| row.get(0)).map_err(|_| StorageError::Failed)?;
        if mixed {
            return Ok(IssueOutcome::Conflict);
        }
    }
    let existing = conn
        .query_row(
            &format!(
                "SELECT {LEDGER_FIELDS} FROM cloud_operation_ledger
        WHERE account_scope = ?1 AND kind = ?2 AND request_id = ?3 AND operation_key = ?4"
            ),
            params![
                value.account,
                kind_str(value.kind),
                value.request_id,
                value.key
            ],
            read_ledger,
        )
        .optional()
        .map_err(|_| StorageError::Failed)?;
    if let Some(existing) = existing {
        return Ok(if existing.same_intent(value) {
            IssueOutcome::Replayed(existing)
        } else {
            IssueOutcome::Conflict
        });
    }
    let other_kind: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM cloud_operation_ledger
        WHERE account_scope = ?1 AND request_id = ?2 AND kind <> ?3)
        OR (?3 <> 'upload' AND EXISTS(SELECT 1 FROM transfer_requests WHERE account_scope = ?1 AND request_id = ?2))",
        params![value.account, value.request_id, kind_str(value.kind)], |row| row.get(0))
        .map_err(|_| StorageError::Failed)?;
    if other_kind {
        return Ok(IssueOutcome::Conflict);
    }
    conn.execute(
        "INSERT INTO cloud_operation_ledger (account_scope, operation_id, kind, request_id,
        operation_key, request_digest, status, attempts, created_at, updated_at)
        VALUES (?1,?2,?3,?4,?5,?6,'pending',0,?7,?7)",
        params![
            value.account,
            value.operation_id.0,
            kind_str(value.kind),
            value.request_id,
            value.key,
            value.digest,
            signed(value.created_at)?
        ],
    )
    .map_err(|_| StorageError::Failed)?;
    Ok(IssueOutcome::Inserted)
}

pub(super) fn update_ledger(
    conn: &Connection,
    value: &Submission,
    previous: SubmissionStatus,
    attempt: u64,
) -> Result<bool, StorageError> {
    use SubmissionStatus::{Confirmed, Failed, OutcomeUnknown, Pending};
    let valid = match (previous, value.status) {
        (Pending, Confirmed | Failed | OutcomeUnknown) | (OutcomeUnknown, Confirmed | Failed) => {
            value.attempts == attempt
        }
        (Failed, Pending) => {
            value.kind == OperationKind::Upload && value.attempts == attempt.saturating_add(1)
        }
        (Pending, Pending) => {
            value.kind == OperationKind::Upload && value.attempts == attempt.saturating_add(1)
        }
        _ => false,
    };
    if !valid {
        return Ok(false);
    }
    let remote_ids = value
        .encode_remote_ids()
        .map_err(|_| StorageError::Failed)?;
    conn.execute(
        "UPDATE cloud_operation_ledger SET status=?3, attempts=?4, remote_ids=?5, extract_id=?6,
        updated_at=?7 WHERE account_scope=?1 AND operation_id=?2 AND status=?8 AND attempts=?9
        AND kind=?10 AND request_id=?11 AND operation_key=?12 AND request_digest=?13",
        params![
            value.account,
            value.operation_id.0,
            status_str(value.status),
            signed(value.attempts)?,
            remote_ids,
            value.extract_id,
            signed(value.updated_at)?,
            status_str(previous),
            signed(attempt)?,
            kind_str(value.kind),
            value.request_id,
            value.key,
            value.digest
        ],
    )
    .map(|rows| rows == 1)
    .map_err(|_| StorageError::Failed)
}

impl SubmissionLedgerStore for SqliteTransferStore {
    fn issue_operation(&self, value: &Submission) -> Result<IssueOutcome, DomainError> {
        let value = value.clone();
        self.call(move |conn| issue_ledger(conn, &value))
            .map_err(|_| DomainError::StorageFailed)
    }

    fn get_operation(
        &self,
        account: &str,
        id: &OperationId,
    ) -> Result<Option<Submission>, DomainError> {
        let (account, id) = (account.to_string(), id.clone());
        self.call_read(move |conn| get_ledger(conn, &account, &id))
            .map_err(|_| DomainError::StorageFailed)
    }

    fn update_operation(
        &self,
        value: &Submission,
        previous: SubmissionStatus,
        attempt: u64,
    ) -> Result<bool, DomainError> {
        let value = value.clone();
        self.call(move |conn| update_ledger(conn, &value, previous, attempt))
            .map_err(|_| DomainError::StorageFailed)
    }

    fn list_unresolved(
        &self,
        account: &str,
        kind: OperationKind,
    ) -> Result<Vec<Submission>, DomainError> {
        let account = account.to_string();
        self.call_read(move |conn| {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT {LEDGER_FIELDS} FROM cloud_operation_ledger
                WHERE account_scope=?1 AND kind=?2 AND status IN ('pending','outcome_unknown')
                ORDER BY created_at, operation_id"
                ))
                .map_err(|_| StorageError::Failed)?;
            stmt.query_map(params![account, kind_str(kind)], read_ledger)
                .and_then(|rows| rows.collect())
                .map_err(|_| StorageError::Failed)
        })
        .map_err(|_| DomainError::StorageFailed)
    }
}

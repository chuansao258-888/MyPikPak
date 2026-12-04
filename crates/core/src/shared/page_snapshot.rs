//! STU-B04/STU-B06: bounded persisted first-page snapshots for network-only
//! pages. The payload is an opaque, secret-free JSON document produced by the
//! caller; rows are keyed by account scope so a snapshot never paints for
//! another account and is deleted with that account's local data.

use mypikpak_domain::error::DomainError;

/// Upper bound for one stored snapshot. First pages are small; the cap keeps a
/// malformed caller from bloating the database.
pub const PAGE_SNAPSHOT_MAX_BYTES: usize = 512 * 1024;

pub trait PageSnapshotStore: Send + Sync {
    fn load(&self, account: &str, key: &str) -> Result<Option<String>, DomainError>;

    fn save(&self, account: &str, key: &str, payload: &str) -> Result<(), DomainError>;

    /// Deletes every snapshot for `account`; called alongside the account's
    /// local-data clear.
    fn clear_account(&self, account: &str) -> Result<(), DomainError>;
}

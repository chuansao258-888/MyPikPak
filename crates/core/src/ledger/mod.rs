pub mod ports;

use mypikpak_domain::transfers::OperationId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationKind {
    Upload,
    Cloud,
    Extract,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmissionStatus {
    Pending,
    Confirmed,
    OutcomeUnknown,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submission {
    pub account: String,
    pub operation_id: OperationId,
    pub kind: OperationKind,
    pub request_id: String,
    pub key: String,
    pub digest: String,
    pub status: SubmissionStatus,
    pub attempts: u64,
    pub remote_ids: Vec<String>,
    pub extract_id: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IssueOutcome {
    Inserted,
    Replayed(Submission),
    Conflict,
}

impl Submission {
    pub fn encode_remote_ids(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&self.remote_ids)
    }

    pub fn decode_remote_ids(value: &str) -> Result<Vec<String>, serde_json::Error> {
        serde_json::from_str(value)
    }

    pub fn same_intent(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.request_id == other.request_id
            && self.key == other.key
            && self.digest == other.digest
    }
}

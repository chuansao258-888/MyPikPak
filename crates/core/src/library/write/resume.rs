use mypikpak_domain::{error::DomainError, library::WriteOpPayload};
pub fn encode_payload(payload: &WriteOpPayload) -> Result<String, DomainError> {
    serde_json::to_string(payload).map_err(|_| DomainError::StorageFailed)
}
pub fn decode_payload(json: &str) -> Result<WriteOpPayload, DomainError> {
    serde_json::from_str(json).map_err(|_| DomainError::StorageFailed)
}

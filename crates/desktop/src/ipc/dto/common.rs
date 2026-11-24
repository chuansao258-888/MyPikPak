use mypikpak_core::drive::ReconcileOutcome;
use mypikpak_domain::{drive::BatchItemResult, error::DomainError};
use serde::{Deserialize, Serialize};
use specta::Type;

pub(super) fn required_nullable<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(deserializer)
}

pub(super) fn safe_integer(value: u64) -> Result<u64, DomainError> {
    (value <= 9_007_199_254_740_991)
        .then_some(value)
        .ok_or(DomainError::DriveInvalidResponse)
}

pub(super) fn rfc3339_utc(ms: u64) -> Result<String, DomainError> {
    let ms = safe_integer(ms)?;
    Ok(mypikpak_domain::time::format_rfc3339_utc_ms(ms as i64))
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReconcileInputDto {
    pub mutation_receipt_id: String,
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BatchItemResultDto {
    entry_id: String,
    name: String,
    outcome: MutationOutcomeDtoAlias,
    #[serde(skip_serializing_if = "Option::is_none")]
    final_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    operation_id: Option<String>,
}

type MutationOutcomeDtoAlias = mypikpak_domain::drive::MutationOutcome;

impl From<BatchItemResult> for BatchItemResultDto {
    fn from(item: BatchItemResult) -> Self {
        Self {
            entry_id: item.entry_id.0,
            name: item.name,
            outcome: item.outcome,
            final_name: item.final_name,
            code: item.code,
            operation_id: item.receipt.map(|receipt| receipt.0),
        }
    }
}

pub fn batch_results(items: Vec<BatchItemResult>) -> Vec<BatchItemResultDto> {
    items.into_iter().map(BatchItemResultDto::from).collect()
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BatchResultsDto {
    pub results: Vec<BatchItemResultDto>,
}

#[derive(Serialize, Type)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ReconcileResultDto {
    Resolved { results: Vec<BatchItemResultDto> },
    Unresolved { results: Vec<BatchItemResultDto> },
}

impl From<ReconcileOutcome> for ReconcileResultDto {
    fn from(value: ReconcileOutcome) -> Self {
        match value {
            ReconcileOutcome::Resolved { results } => Self::Resolved {
                results: batch_results(results),
            },
            ReconcileOutcome::Unresolved { results } => Self::Unresolved {
                results: batch_results(results),
            },
        }
    }
}

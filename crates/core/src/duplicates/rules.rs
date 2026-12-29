use std::collections::HashSet;

use mypikpak_domain::{duplicates::KeepRule, error::DomainError};

use crate::limits::DUPLICATE_KEEP_RULES_MAX;

/// Validates a complete rule list before it can cross a write boundary.
pub fn validate_keep_rules(rules: &[KeepRule]) -> Result<(), DomainError> {
    if rules.len() > DUPLICATE_KEEP_RULES_MAX {
        return Err(DomainError::InvalidInput);
    }
    let mut plain_kinds = HashSet::new();
    let mut folder_kinds = HashSet::new();
    for rule in rules {
        if rule.kind.needs_folder() {
            let Some(folder) = &rule.folder else {
                return Err(DomainError::InvalidInput);
            };
            if folder.id.0.trim().is_empty() || folder.name.trim().is_empty() {
                return Err(DomainError::InvalidInput);
            }
            if folder.name.chars().count() > 255 {
                return Err(DomainError::InvalidInput);
            }
            if !folder_kinds.insert((rule.kind, folder.id.0.as_str())) {
                return Err(DomainError::InvalidInput);
            }
        } else {
            if rule.folder.is_some() || !plain_kinds.insert(rule.kind) {
                return Err(DomainError::InvalidInput);
            }
        }
    }
    Ok(())
}

pub fn encode_keep_rules(rules: &[KeepRule]) -> Result<String, DomainError> {
    validate_keep_rules(rules)?;
    serde_json::to_string(rules).map_err(|_| DomainError::StorageFailed)
}

/// Returns `None` for malformed JSON or a list that no longer passes validation.
pub fn decode_keep_rules(json: &str) -> Option<Vec<KeepRule>> {
    let rules: Vec<KeepRule> = serde_json::from_str(json).ok()?;
    validate_keep_rules(&rules).ok()?;
    Some(rules)
}

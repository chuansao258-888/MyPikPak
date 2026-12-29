use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, MutationOutcome, MutationReceiptId},
    error::DomainError,
    share::{
        CreatedShare, SaveTarget, ShareDetail, ShareExpiration, ShareId, ShareListLink,
        ShareListQuery, ShareRecord,
    },
};
use std::collections::{HashMap, VecDeque};

use crate::shared::cursor_chain::CursorChains;

use crate::limits::MAX_LEDGER;
use crate::limits::MAX_TICKETS;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Digest {
    Create(Vec<String>, ShareExpiration, bool),
    Update(ShareId, ShareExpiration),
    Save(Vec<String>, SaveTarget, String),
    Revoke,
}

#[derive(Clone)]
pub(super) enum Settlement {
    Created(CreatedShare),
    Updated(ShareRecord),
    Saved(SavedShare),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedShare {
    pub share_code: String,
    pub outcome: mypikpak_domain::share::ResolveOutcome,
}

#[derive(Clone)]
pub struct SavedShare {
    pub results: Vec<BatchItemResult>,
    pub target_label: String,
    pub created_ids: Vec<EntryId>,
    pub landed: Option<LandedFolder>,
    pub move_failed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandedFolder {
    pub id: Option<EntryId>,
    pub name: String,
}

#[derive(Clone)]
pub(super) enum Observation {
    Share {
        id: Option<ShareId>,
        name: Option<String>,
        expiration: String,
        before: Option<Vec<ShareId>>,
    },
    Save {
        before: Option<Vec<EntryId>>,
        items: Vec<BatchItemResult>,
    },
    Revoke(Vec<BatchItemResult>),
}

#[derive(Clone)]
pub(super) struct LedgerEntry {
    pub digest: Digest,
    pub receipt: MutationReceiptId,
    pub observation: Observation,
    pub result: Result<Settlement, DomainError>,
    clipboard_copied: Option<bool>,
}

#[derive(Default)]
pub(super) struct ShareState {
    pub session: String,
    pub landing_id: Option<EntryId>,
    sequence: u64,
    ledger: VecDeque<(String, LedgerEntry)>,
    tickets: VecDeque<(String, Vec<ShareId>)>,
    chains: CursorChains<ShareListQuery>,
    detail_cache: HashMap<ShareId, ShareDetail>,
}

impl ShareState {
    pub fn select(&mut self, session: &str) {
        if self.session != session {
            *self = Self {
                session: session.into(),
                sequence: self.sequence,
                ..Self::default()
            };
            self.chains.select_session(session);
        }
    }

    fn sequence(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }

    pub fn lookup(&self, request: &str) -> Option<&LedgerEntry> {
        self.ledger
            .iter()
            .find(|(key, _)| key == request)
            .map(|(_, entry)| entry)
    }

    pub fn reserve(
        &mut self,
        request: &str,
        digest: Digest,
        observation: Observation,
    ) -> MutationReceiptId {
        let number = self.sequence();
        let receipt = MutationReceiptId(format!("{}:{number}", self.session));
        if self.ledger.len() == MAX_LEDGER {
            self.ledger.pop_front();
        }
        self.ledger.push_back((
            request.into(),
            LedgerEntry {
                digest,
                receipt: receipt.clone(),
                observation,
                result: Err(DomainError::MutationUnknown),
                clipboard_copied: None,
            },
        ));
        receipt
    }

    pub fn settle(&mut self, request: &str, result: Result<Settlement, DomainError>) {
        let Some((_, entry)) = self.ledger.iter_mut().find(|(key, _)| key == request) else {
            return;
        };
        entry.result = result;
    }

    pub fn record_revoke(&mut self, mut items: Vec<BatchItemResult>) -> Vec<BatchItemResult> {
        if items
            .iter()
            .any(|item| item.outcome == MutationOutcome::Unknown)
        {
            // An internal key cannot equal an IPC request ID, which rejects control characters.
            let key = format!("\0revoke:{}", self.sequence);
            let receipt = self.reserve(&key, Digest::Revoke, Observation::Revoke(items.clone()));
            for item in &mut items {
                if item.outcome == MutationOutcome::Unknown {
                    item.receipt = Some(receipt.clone());
                }
            }
        }
        items
    }

    pub fn copy_creation_once(
        &mut self,
        request: &str,
        copy: impl FnOnce() -> bool,
    ) -> Result<bool, DomainError> {
        let (_, entry) = self
            .ledger
            .iter_mut()
            .find(|(key, _)| key == request)
            .filter(|(_, entry)| matches!(entry.result, Ok(Settlement::Created(_))))
            .ok_or(DomainError::OperationNotFound)?;
        Ok(*entry.clipboard_copied.get_or_insert_with(copy))
    }

    pub fn receipt(&self, id: &MutationReceiptId) -> Option<&LedgerEntry> {
        self.ledger
            .iter()
            .find(|(_, entry)| entry.receipt == *id)
            .map(|(_, entry)| entry)
    }

    pub fn issue(&mut self, token: String, ids: Vec<ShareId>) -> Result<(), DomainError> {
        self.tickets.retain(|(_, previous)| *previous == ids);
        if self.tickets.iter().any(|(previous, _)| previous == &token) {
            return Err(DomainError::StorageFailed);
        }
        if self.tickets.len() == MAX_TICKETS {
            self.tickets.pop_front();
        }
        self.tickets.push_back((token, ids));
        Ok(())
    }

    pub fn consume(&mut self, token: &str) -> Result<Vec<ShareId>, DomainError> {
        let index = self
            .tickets
            .iter()
            .position(|(key, _)| key == token)
            .ok_or(DomainError::ConfirmationInvalidated)?;
        let Some((_, ids)) = self.tickets.remove(index) else {
            return Err(DomainError::ConfirmationInvalidated);
        };
        Ok(ids)
    }

    pub fn cursor(
        &mut self,
        query: &ShareListQuery,
        reference: &str,
    ) -> Result<(u64, String), DomainError> {
        self.chains.resolve(query, reference)
    }

    pub fn check_chain(&self, id: u64) -> Result<(), DomainError> {
        self.chains.check_live(Some(id))
    }

    pub fn next(
        &mut self,
        query: ShareListQuery,
        id: Option<u64>,
        upstream: String,
    ) -> Result<String, DomainError> {
        self.chains.issue(query, id, None, upstream)
    }

    pub fn cached_detail(&self, id: &ShareId) -> Option<ShareDetail> {
        self.detail_cache.get(id).cloned()
    }

    pub fn cache_detail(&mut self, detail: ShareDetail) {
        if !detail.share_url.is_empty() {
            self.detail_cache.insert(detail.record.id.clone(), detail);
        }
    }

    pub fn cache_list_links(
        &mut self,
        items: &[ShareRecord],
        links: &HashMap<ShareId, ShareListLink>,
    ) {
        for item in items {
            if let Some(link) = links.get(&item.id)
                && !link.share_url.is_empty()
            {
                self.detail_cache.insert(
                    item.id.clone(),
                    CreatedShare {
                        record: item.clone(),
                        share_url: link.share_url.clone(),
                        passcode: link.pass_code.clone(),
                    },
                );
            }
        }
    }

    pub fn evict_details(&mut self, ids: &[ShareId]) {
        for id in ids {
            self.detail_cache.remove(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settle_missing_request_is_a_noop() {
        let mut state = ShareState::default();
        state.settle("missing", Err(DomainError::MutationUnknown));
        assert!(state.lookup("missing").is_none());
    }
}

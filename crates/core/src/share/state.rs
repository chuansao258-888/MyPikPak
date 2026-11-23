use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, MutationOutcome, MutationReceiptId},
    error::DomainError,
    share::{CreatedShare, ShareExpiration, ShareId, ShareListQuery, ShareRecord},
};
use std::collections::{HashMap, VecDeque};

const MAX_LEDGER: usize = 512;
const MAX_TICKETS: usize = 128;
const MAX_CHAINS: usize = 16;
const MAX_CURSORS: usize = 4096;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Digest {
    Create(Vec<String>, ShareExpiration, bool),
    Update(ShareId, ShareExpiration),
    Save(Vec<String>, Option<EntryId>, u64),
    Revoke,
}

#[derive(Clone)]
pub(super) enum Settlement {
    Created(CreatedShare),
    Updated(ShareRecord),
    Saved(SavedShare),
}
#[derive(Clone)]
pub struct SavedShare {
    pub results: Vec<BatchItemResult>,
    pub target_label: String,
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
        target: Option<EntryId>,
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
    sequence: u64,
    ledger: VecDeque<(String, LedgerEntry)>,
    tickets: VecDeque<(String, Vec<ShareId>)>,
    chains: VecDeque<Chain>,
}

struct Chain {
    id: u64,
    query: ShareListQuery,
    upstream: HashMap<u64, String>,
    references: HashMap<String, u64>,
    exhausted: bool,
}

impl ShareState {
    pub fn select(&mut self, session: &str) {
        if self.session != session {
            *self = Self {
                session: session.into(),
                sequence: self.sequence,
                ..Self::default()
            };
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
        let (_, entry) = self
            .ledger
            .iter_mut()
            .find(|(key, _)| key == request)
            .expect("write gate retains reserved share mutation");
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
        Ok(self.tickets.remove(index).unwrap().1)
    }

    pub fn cursor(
        &mut self,
        query: &ShareListQuery,
        reference: &str,
    ) -> Result<(u64, String), DomainError> {
        let (session, number) = reference
            .rsplit_once(":share:")
            .ok_or(DomainError::InvalidInput)?;
        let number: u64 = number.parse().map_err(|_| DomainError::InvalidInput)?;
        if session != self.session || reference != format!("{session}:share:{number}") {
            return Err(DomainError::InvalidInput);
        }
        let index = self
            .chains
            .iter()
            .position(|chain| chain.query == *query && chain.upstream.contains_key(&number))
            .ok_or(DomainError::InvalidInput)?;
        let chain = self.chains.remove(index).unwrap();
        let result = if chain.exhausted {
            Err(DomainError::DrivePaginationLimit)
        } else {
            Ok((chain.id, chain.upstream[&number].clone()))
        };
        self.chains.push_back(chain);
        result
    }

    pub fn check_chain(&self, id: u64) -> Result<(), DomainError> {
        let chain = self
            .chains
            .iter()
            .find(|chain| chain.id == id)
            .ok_or(DomainError::InvalidInput)?;
        if chain.exhausted {
            return Err(DomainError::DrivePaginationLimit);
        }
        Ok(())
    }

    pub fn next(
        &mut self,
        query: ShareListQuery,
        id: Option<u64>,
        upstream: String,
    ) -> Result<String, DomainError> {
        if upstream.trim().is_empty() || upstream.len() > MAX_CURSORS {
            return Err(DomainError::DriveInvalidResponse);
        }
        let index = match id {
            Some(id) => self
                .chains
                .iter()
                .position(|chain| chain.id == id)
                .ok_or(DomainError::InvalidInput)?,
            None => {
                if self.chains.len() == MAX_CHAINS {
                    self.chains.pop_front();
                }
                let id = self.sequence();
                self.chains.push_back(Chain {
                    id,
                    query,
                    upstream: HashMap::new(),
                    references: HashMap::new(),
                    exhausted: false,
                });
                self.chains.len() - 1
            }
        };
        let mut chain = self.chains.remove(index).unwrap();
        let result = if let Some(reference) = chain.references.get(&upstream) {
            Ok(*reference)
        } else if chain.upstream.len() >= MAX_CURSORS {
            chain.exhausted = true;
            Err(DomainError::DrivePaginationLimit)
        } else {
            let reference = self.sequence();
            chain.upstream.insert(reference, upstream.clone());
            chain.references.insert(upstream, reference);
            Ok(reference)
        };
        self.chains.push_back(chain);
        result.map(|reference| format!("{}:share:{reference}", self.session))
    }
}

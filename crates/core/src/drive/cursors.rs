use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use mypikpak_domain::error::DomainError;

const MAX_CHAINS: usize = 16;
const MAX_CURSORS: usize = 4096;
const MAX_UPSTREAM_BYTES: usize = 4096;

struct Chain<Q> {
    id: u64,
    query: Q,
    upstream: HashMap<u64, Arc<str>>,
    references: HashMap<Arc<str>, u64>,
    limit_reached: bool,
}

pub(super) struct CursorChains<Q> {
    session_id: String,
    sequence: u64,
    chains: VecDeque<Chain<Q>>,
}

impl<Q> Default for CursorChains<Q> {
    fn default() -> Self {
        Self {
            session_id: String::new(),
            sequence: 0,
            chains: VecDeque::new(),
        }
    }
}

impl<Q: PartialEq + Clone> CursorChains<Q> {
    pub(super) fn select_session(&mut self, session_id: &str) {
        if self.session_id != session_id {
            self.chains.clear();
            self.session_id = session_id.to_owned();
        }
    }

    pub(super) fn resolve(
        &mut self,
        query: &Q,
        reference: &str,
    ) -> Result<(u64, String), DomainError> {
        let (session, number) = reference
            .rsplit_once(':')
            .ok_or(DomainError::InvalidInput)?;
        let number = number
            .parse::<u64>()
            .map_err(|_| DomainError::InvalidInput)?;
        if session != self.session_id || reference != self.reference(number) {
            return Err(DomainError::InvalidInput);
        }
        let (index, upstream) = self
            .chains
            .iter()
            .enumerate()
            .find_map(|(index, chain)| {
                (&chain.query == query)
                    .then(|| chain.upstream.get(&number))
                    .flatten()
                    .map(|cursor| (index, cursor.to_string()))
            })
            .ok_or(DomainError::InvalidInput)?;
        let chain = self.chains.remove(index).unwrap();
        let (id, limit_reached) = (chain.id, chain.limit_reached);
        self.chains.push_back(chain);
        if limit_reached {
            return Err(DomainError::DrivePaginationLimit);
        }
        Ok((id, upstream))
    }

    pub(super) fn check_live(&self, chain: Option<u64>) -> Result<(), DomainError> {
        if let Some(id) = chain {
            let live = self
                .chains
                .iter()
                .find(|chain| chain.id == id)
                .ok_or(DomainError::InvalidInput)?;
            if live.limit_reached {
                return Err(DomainError::DrivePaginationLimit);
            }
        }
        Ok(())
    }

    pub(super) fn issue(
        &mut self,
        query: Q,
        chain: Option<u64>,
        upstream: String,
    ) -> Result<String, DomainError> {
        if upstream.trim().is_empty() || upstream.len() > MAX_UPSTREAM_BYTES {
            return Err(DomainError::DriveInvalidResponse);
        }
        let index = match chain {
            Some(id) => self
                .chains
                .iter()
                .position(|chain| chain.id == id)
                .ok_or(DomainError::InvalidInput)?,
            None => {
                if self.chains.len() == MAX_CHAINS {
                    self.chains.pop_front();
                }
                self.chains.push_back(Chain {
                    id: self.sequence,
                    query,
                    upstream: HashMap::new(),
                    references: HashMap::new(),
                    limit_reached: false,
                });
                self.chains.len() - 1
            }
        };

        let mut chain = self.chains.remove(index).unwrap();
        let result = if let Some(reference) = chain.references.get(upstream.as_str()) {
            Ok(self.reference(*reference))
        } else if chain.references.len() == MAX_CURSORS {
            chain.limit_reached = true;
            Err(DomainError::DrivePaginationLimit)
        } else {
            let reference = self.sequence;
            self.sequence = self
                .sequence
                .checked_add(1)
                .expect("drive cursor sequence exhausted");
            let upstream: Arc<str> = upstream.into();
            chain.references.insert(upstream.clone(), reference);
            chain.upstream.insert(reference, upstream);
            Ok(self.reference(reference))
        };
        self.chains.push_back(chain);
        result
    }

    fn reference(&self, number: u64) -> String {
        format!("{}:{number}", self.session_id)
    }
}

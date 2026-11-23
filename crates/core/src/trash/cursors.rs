use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use mypikpak_domain::{error::DomainError, trash::TrashListQuery};

const MAX_CHAINS: usize = 16;
const MAX_CURSORS: usize = 4096;
const MAX_UPSTREAM_BYTES: usize = 4096;

struct Chain {
    id: u64,
    query: TrashListQuery,
    upstream: HashMap<u64, Arc<str>>,
    references: HashMap<Arc<str>, u64>,
    limit_reached: bool,
}

#[derive(Default)]
pub(super) struct TrashCursorChains {
    session_id: String,
    sequence: u64,
    chains: VecDeque<Chain>,
}

impl TrashCursorChains {
    pub(super) fn select_session(&mut self, session_id: &str) {
        if self.session_id != session_id {
            self.chains.clear();
            self.session_id = session_id.to_owned();
        }
    }

    pub(super) fn resolve(
        &mut self,
        query: &TrashListQuery,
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
        query: TrashListQuery,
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
                .expect("trash cursor sequence exhausted");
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

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::drive::{FilterCategory, SortDirection};

    fn query(cursor: &str) -> TrashListQuery {
        TrashListQuery {
            cursor: Some(cursor.into()),
            filter_category: FilterCategory::All,
            sort_direction: SortDirection::Desc,
        }
    }

    #[test]
    fn evicts_oldest_chain_at_sixteen() {
        let mut chains = TrashCursorChains::default();
        chains.select_session("s");
        let mut cursors = Vec::new();
        for n in 0..17 {
            cursors.push(
                chains
                    .issue(query(&format!("q{n}")), None, format!("u{n}"))
                    .unwrap(),
            );
        }
        assert_eq!(chains.chains.len(), 16);
        // The oldest chain was evicted.
        assert_eq!(
            chains.resolve(&query("q0"), &cursors[0]),
            Err(DomainError::InvalidInput)
        );
        // The newest chain is live and its upstream round-trips.
        let (_, upstream) = chains.resolve(&query("q16"), &cursors[16]).unwrap();
        assert_eq!(upstream, "u16");
        // Switching sessions clears the registry.
        chains.select_session("t");
        assert!(chains.chains.is_empty());
    }
}

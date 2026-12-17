//! The single cursor-chain registry shared by drive, trash and share (CA-1).
//!
//! A chain binds a query to upstream provider tokens; a client-visible cursor
//! is `"{session}:{number}"` and resolves back to `(chain id, upstream token)`.
//! Eviction is LRU-by-chain (resolved/issued chains move to the back).

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use mypikpak_domain::{error::DomainError, session::AccountScope};

use crate::session::SessionService;

pub(crate) use crate::limits::MAX_CHAINS;
pub(crate) use crate::limits::MAX_CURSORS;
pub(crate) use crate::limits::MAX_UPSTREAM_BYTES;

struct Chain<Q> {
    id: u64,
    query: Q,
    upstream: HashMap<u64, Arc<str>>,
    references: HashMap<Arc<str>, u64>,
    positions: HashMap<Arc<str>, usize>,
    limit_reached: bool,
}

pub(crate) struct CursorChains<Q> {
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
    pub(crate) fn select_session(&mut self, session_id: &str) {
        if self.session_id != session_id {
            self.chains.clear();
            self.session_id = session_id.to_owned();
        }
    }

    pub(crate) fn resolve(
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
        let Some(chain) = self.chains.remove(index) else {
            return Err(DomainError::InvalidInput);
        };
        let (id, limit_reached) = (chain.id, chain.limit_reached);
        self.chains.push_back(chain);
        if limit_reached {
            return Err(DomainError::DrivePaginationLimit);
        }
        Ok((id, upstream))
    }

    pub(crate) fn check_live(&self, chain: Option<u64>) -> Result<(), DomainError> {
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

    pub(crate) fn issue(
        &mut self,
        query: Q,
        chain: Option<u64>,
        from: Option<&str>,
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
                    positions: HashMap::new(),
                    limit_reached: false,
                });
                self.chains.len() - 1
            }
        };

        let Some(mut chain) = self.chains.remove(index) else {
            return Err(DomainError::InvalidInput);
        };
        let result = if let Some(reference) = chain.references.get(upstream.as_str()) {
            // PV2-08: an upstream token already issued earlier in this chain
            // that points back before the page just read is a paging cycle
            // (T1 -> T2 -> T1); re-reading a page keeps working.
            let cycles_back = chain
                .positions
                .get(upstream.as_str())
                .zip(from.and_then(|from| chain.positions.get(from)))
                .is_some_and(|(seen, current)| seen < current);
            if cycles_back {
                Err(DomainError::DriveInvalidResponse)
            } else {
                Ok(self.reference(*reference))
            }
        } else if chain.references.len() == MAX_CURSORS {
            chain.limit_reached = true;
            Err(DomainError::DrivePaginationLimit)
        } else {
            let reference = self.sequence;
            let Some(next_sequence) = self.sequence.checked_add(1) else {
                self.chains.push_back(chain);
                return Err(DomainError::DrivePaginationLimit);
            };
            self.sequence = next_sequence;
            let upstream: Arc<str> = upstream.into();
            chain
                .positions
                .insert(upstream.clone(), chain.references.len());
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

pub(crate) fn with_session_cursor<Q, T>(
    session: &SessionService,
    expected_session_id: &str,
    chains: &std::sync::Mutex<CursorChains<Q>>,
    resolve: impl FnOnce(&mut CursorChains<Q>) -> Result<T, DomainError>,
) -> Result<(u64, AccountScope, T), DomainError>
where
    Q: PartialEq + Clone,
{
    session.with_committed_account(expected_session_id, None, |epoch, account| {
        let mut chains = crate::shared::sync::lock(chains);
        chains.select_session(expected_session_id);
        let resolved = resolve(&mut chains)?;
        Ok((epoch, account.clone(), resolved))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::{
        drive::{FilterCategory, SortDirection},
        trash::TrashListQuery,
    };

    fn query(cursor: &str) -> TrashListQuery {
        TrashListQuery {
            cursor: Some(cursor.into()),
            filter_category: FilterCategory::All,
            sort_direction: SortDirection::Desc,
            rediscover: false,
        }
    }

    #[test]
    fn evicts_oldest_chain_at_sixteen() {
        let mut chains: CursorChains<TrashListQuery> = CursorChains::default();
        chains.select_session("s");
        let mut cursors = Vec::new();
        for n in 0..17 {
            cursors.push(
                chains
                    .issue(query(&format!("q{n}")), None, None, format!("u{n}"))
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

    #[test]
    fn two_token_cycle_is_rejected() {
        // PV2-08: T1 -> T2 -> T1 pages backwards in the same chain.
        let mut chains: CursorChains<TrashListQuery> = CursorChains::default();
        chains.select_session("s");
        let base = query("same");
        let k1 = chains.issue(base.clone(), None, None, "T1".into()).unwrap();
        let (chain, up1) = chains.resolve(&base, &k1).unwrap();
        let k2 = chains
            .issue(base.clone(), Some(chain), Some(&up1), "T2".into())
            .unwrap();
        let (_, up2) = chains.resolve(&base, &k2).unwrap();
        assert_eq!(
            chains.issue(base, Some(chain), Some(&up2), "T1".into()),
            Err(DomainError::DriveInvalidResponse)
        );
    }

    #[test]
    fn repeating_a_page_reissues_the_same_reference() {
        // Re-reading page T1 with the same cursor still yields T2 -> k2.
        let mut chains: CursorChains<TrashListQuery> = CursorChains::default();
        chains.select_session("s");
        let base = query("same");
        let k1 = chains.issue(base.clone(), None, None, "T1".into()).unwrap();
        let (chain, up1) = chains.resolve(&base, &k1).unwrap();
        let k2 = chains
            .issue(base.clone(), Some(chain), Some(&up1), "T2".into())
            .unwrap();
        let repeated = chains
            .issue(base.clone(), Some(chain), Some(&up1), "T2".into())
            .unwrap();
        assert_eq!(repeated, k2);
        // The current page repeating its own token stays usable too.
        let same = chains
            .issue(base, Some(chain), Some(&up1), "T1".into())
            .unwrap();
        assert_eq!(same, k1);
    }

    #[test]
    fn cursor_sequence_overflow_returns_pagination_limit() {
        let mut chains: CursorChains<u32> = CursorChains::default();
        chains.select_session("s");
        chains.sequence = u64::MAX;
        assert!(matches!(
            chains.issue(1, None, None, "T1".into()),
            Err(DomainError::DrivePaginationLimit)
        ));
    }
}

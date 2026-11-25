use mypikpak_domain::{
    error::DomainError,
    playback::{HistoryClearScope, HistoryClearToken, HistoryFilter},
};

use super::record::HistoryService;

pub const CLEAR_TOKEN_LIMIT: usize = 64;

pub(super) struct TokenRecord {
    pub(super) token: HistoryClearToken,
    pub(super) session_id: String,
    pub(super) account: String,
    pub(super) scope: HistoryClearScope,
}

impl HistoryService {
    pub fn issue_clear_token(
        &self,
        expected_session_id: &str,
        scope: HistoryClearScope,
    ) -> Result<(HistoryClearToken, u64), DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        let affected_count = self
            .store
            .list(&account, HistoryFilter::All)
            .map_err(|_| DomainError::StorageFailed)?
            .into_iter()
            .filter(|entry| scope_matches(&entry.entry_id.0, &scope))
            .count() as u64;
        let raw = (self.token_source)().ok_or(DomainError::StorageFailed)?;
        self.refence(expected_session_id, epoch)?;
        let token = HistoryClearToken::new(raw);
        let mut tokens = self.tokens.lock().unwrap();
        if tokens.len() >= CLEAR_TOKEN_LIMIT {
            tokens.pop_front();
        }
        tokens.push_back(TokenRecord {
            token: token.clone(),
            session_id: expected_session_id.to_owned(),
            account,
            scope,
        });
        Ok((token, affected_count))
    }

    pub fn clear(
        &self,
        expected_session_id: &str,
        scope: HistoryClearScope,
        token: &HistoryClearToken,
    ) -> Result<(u64, u64), DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        // Issue registers, execution consumes once regardless of outcome (§5).
        let matched = {
            let mut tokens = self.tokens.lock().unwrap();
            let index = tokens
                .iter()
                .position(|record| record.token == *token)
                .ok_or(DomainError::ConfirmationInvalidated)?;
            let record = tokens.remove(index).expect("position just found");
            record.session_id == expected_session_id
                && record.account == account
                && record.scope == scope
        };
        if !matched {
            return Err(DomainError::ConfirmationInvalidated);
        }
        let result = self
            .store
            .clear(&account, &scope)
            .map_err(|_| DomainError::StorageFailed)?;
        {
            let mut sessions = self.sessions.lock().unwrap();
            for state in sessions.values_mut() {
                let in_scope = state.account == account
                    && match &scope {
                        HistoryClearScope::All => true,
                        HistoryClearScope::Entry(id) => id.0 == state.entry_id,
                    };
                if in_scope {
                    state.stale = true;
                }
            }
        }
        self.refence(expected_session_id, epoch)?;
        Ok(result)
    }
}

fn scope_matches(entry_id: &str, scope: &HistoryClearScope) -> bool {
    match scope {
        HistoryClearScope::All => true,
        HistoryClearScope::Entry(id) => id.0 == entry_id,
    }
}

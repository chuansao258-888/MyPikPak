//! Trash listing with cursor chains and scope discovery.

use mypikpak_domain::{error::DomainError, trash::TrashListQuery};

use crate::trash::views::{TRASH_LIST_OPERATION, TrashListOutcome};

use crate::trash::service::{TrashService, discover_scope};

impl TrashService {
    pub async fn list_trash(
        &self,
        expected_session_id: &str,
        mut query: TrashListQuery,
    ) -> Result<TrashListOutcome, DomainError> {
        let remote = self.raw_remote(TRASH_LIST_OPERATION)?;
        if expected_session_id.trim().is_empty()
            || query
                .cursor
                .as_ref()
                .is_some_and(|cursor| cursor.trim().is_empty())
        {
            return Err(DomainError::InvalidInput);
        }
        let cursor = query.cursor.take();
        let rediscover = std::mem::take(&mut query.rediscover);
        let (epoch, account, continuation, needs_discovery) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    let mut chains = crate::shared::sync::lock(&self.cursors);
                    chains.select_session(expected_session_id);
                    crate::shared::sync::lock(&self.ledger).select_session(expected_session_id);
                    crate::shared::sync::lock(&self.tokens).select_session(expected_session_id);
                    let mut scope = crate::shared::sync::lock(&self.scope);
                    scope.select_session(expected_session_id);
                    let needs_discovery = rediscover || scope.discovered.is_none();
                    let continuation = cursor
                        .as_deref()
                        .map(|cursor| chains.resolve(&query, cursor))
                        .transpose()?;
                    Ok((epoch, account.clone(), continuation, needs_discovery))
                })?;
        let chain_query = query.clone();
        query.cursor = continuation.as_ref().map(|(_, upstream)| upstream.clone());
        let (page, discovered) = if needs_discovery {
            let discovered = discover_scope(remote, &account).await?;
            let page = remote.list_trash(&account, &query).await;
            (page, Some(discovered))
        } else {
            (remote.list_trash(&account, &query).await, None)
        };
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                let mut chains = crate::shared::sync::lock(&self.cursors);
                let chain = continuation.as_ref().map(|(id, _)| *id);
                chains.check_live(chain)?;
                let mut scope = crate::shared::sync::lock(&self.scope);
                if let Some(discovered) = discovered {
                    scope.note_discovered(discovered);
                }
                let mut page = page?;
                let from = continuation.as_ref().map(|(_, upstream)| upstream.as_str());
                page.next_cursor = page
                    .next_cursor
                    .map(|upstream| chains.issue(chain_query, chain, from, upstream))
                    .transpose()?;
                Ok(TrashListOutcome {
                    page,
                    scope: scope.snapshot(),
                })
            })
    }
}

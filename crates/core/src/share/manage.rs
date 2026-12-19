//! Share listing, metadata update and revoke flows.

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, MutationOutcome},
    error::DomainError,
    share::{
        ConfirmationTicket, ShareDetail, ShareExpiration, ShareId, ShareListPage, ShareListQuery,
        ShareRecord,
    },
};

use crate::share::{
    state::{Digest, Observation, Settlement},
    views::{
        SHARE_GET_OPERATION, SHARE_LIST_OPERATION, SHARE_REVOKE_OPERATION, SHARE_UPDATE_OPERATION,
    },
};

use crate::share::service::{
    ShareService, batch_item, normalize_ids, sorted, validate_expiration, validate_text,
};

impl ShareService {
    pub async fn list(
        &self,
        session: &str,
        mut query: ShareListQuery,
    ) -> Result<ShareListPage, DomainError> {
        let remote = self.remote(SHARE_LIST_OPERATION)?;
        let reference = query.cursor.take();
        let (epoch, account, continuation) =
            self.scoped(session, None, |epoch, account, state| {
                let continuation = reference
                    .as_deref()
                    .map(|value| state.cursor(&query, value))
                    .transpose()?;
                Ok((epoch, account.clone(), continuation))
            })?;
        let scope = query.clone();
        let chain = continuation.map(|(id, upstream)| {
            query.cursor = Some(upstream);
            id
        });
        let result = remote.list(&account, &query).await;
        self.scoped(session, Some(epoch), |_, _, state| {
            if let Some(id) = chain {
                state.check_chain(id)?;
            }
            let mut page = result?;
            state.cache_list_links(&page.items, &page.links);
            page.next_cursor = page
                .next_cursor
                .map(|upstream| state.next(scope, chain, upstream))
                .transpose()?;
            Ok(page)
        })
    }

    pub async fn get(&self, session: &str, id: ShareId) -> Result<ShareDetail, DomainError> {
        validate_text(&id.0)?;
        let (epoch, account, cached) = self.scoped(session, None, |epoch, account, state| {
            Ok((epoch, account.clone(), state.cached_detail(&id)))
        })?;
        if let Some(detail) = cached {
            return Ok(detail);
        }
        let remote = self.remote(SHARE_GET_OPERATION)?;
        let result = remote.get(&account, &id).await;
        self.scoped(session, Some(epoch), |_, _, state| {
            let detail = result?;
            state.cache_detail(detail.clone());
            Ok(detail)
        })
    }

    pub async fn update(
        &self,
        session: &str,
        request: &str,
        id: ShareId,
        expiration: ShareExpiration,
    ) -> Result<ShareRecord, DomainError> {
        let remote = self.remote(SHARE_UPDATE_OPERATION)?;
        validate_text(&id.0)?;
        validate_expiration(&expiration, self.clock.today_local())?;
        let digest = Digest::Update(id.clone(), expiration.clone());
        let _write = self.write_gate.lock().await;
        let (epoch, account, previous) = self.replay(session, request, &digest)?;
        if let Some(Settlement::Updated(record)) = previous {
            return Ok(record);
        }
        self.reserve(
            session,
            epoch,
            request,
            digest,
            Observation::Share {
                id: Some(id.clone()),
                name: None,
                expiration: expiration.display_label(),
                before: None,
            },
        )?;
        let response = remote.update(&account, &id, &expiration).await;
        let cached = response.as_ref().ok().cloned();
        let result = response.map(|detail| Settlement::Updated(detail.record));
        match self.settle(session, epoch, request, result)? {
            Settlement::Updated(record) => {
                if let Some(detail) = cached {
                    self.scoped(session, Some(epoch), |_, _, state| {
                        state.cache_detail(detail);
                        Ok(())
                    })?;
                }
                Ok(record)
            }
            _ => Err(DomainError::StorageFailed),
        }
    }

    pub fn issue_revoke_confirmation(
        &self,
        session: &str,
        ids: Vec<String>,
    ) -> Result<ConfirmationTicket, DomainError> {
        let share_ids: Vec<_> = sorted(&normalize_ids(ids)?)
            .into_iter()
            .map(ShareId)
            .collect();
        self.scoped(session, None, |_, _, state| {
            let token = (self.token_source)().ok_or(DomainError::StorageFailed)?;
            state.issue(token.clone(), share_ids.clone())?;
            Ok(ConfirmationTicket { token, share_ids })
        })
    }

    pub async fn revoke(
        &self,
        session: &str,
        token: &str,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let _write = self.write_gate.lock().await;
        let (epoch, account, ids) = self
            .scoped(session, None, |epoch, account, state| {
                Ok((epoch, account.clone(), state.consume(token)?))
            })
            .map_err(|_| DomainError::ConfirmationInvalidated)?;
        let remote = self.remote(SHARE_REVOKE_OPERATION)?;
        let result = remote.revoke(&account, &ids).await;
        self.scoped(session, Some(epoch), |_, _, state| {
            let items = match result {
                Ok(items) => items,
                Err(DomainError::MutationUnknown) => ids
                    .iter()
                    .map(|id| {
                        batch_item(
                            EntryId(id.0.clone()),
                            String::new(),
                            MutationOutcome::Unknown,
                        )
                    })
                    .collect(),
                Err(error) => return Err(error),
            };
            state.evict_details(&ids);
            Ok(state.record_revoke(items))
        })
    }
}

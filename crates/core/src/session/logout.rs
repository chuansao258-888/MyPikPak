//! Logout: scope resolution and durable credential cleanup.

use std::sync::Arc;

use mypikpak_domain::{error::DomainError, session::AccountScope};

use crate::session::{
    CREDENTIAL_SLOT,
    state::{LogoutFailure, State},
    views::{CleanupMode, LogoutInput},
};

use crate::session::service::SessionService;

impl SessionService {
    pub async fn logout(self: &Arc<Self>, input: LogoutInput) -> Result<(), DomainError> {
        let _ = self.initialized().await;
        let (epoch, attempt, retry) = {
            let mut state = self.state();
            if let Some(revision) = input.retry_revision {
                if input.expected_session_id.is_some() || input.attempt_id.is_some() {
                    return Err(DomainError::InvalidInput);
                }
                let cleanup = state
                    .cleanup
                    .as_ref()
                    .filter(|cleanup| {
                        cleanup
                            .failure
                            .as_ref()
                            .is_some_and(|failure| failure.revision == revision)
                    })
                    .ok_or(DomainError::SessionChanged)?;
                (cleanup.epoch, None, Some(revision))
            } else {
                let scope = Self::logout_scope(&state, input)?;
                let attempt = state.revoke_memory(Some(scope));
                if let Some(cleanup) = &mut state.cleanup {
                    cleanup.explicit_logout = true;
                }
                (state.epoch, attempt, None)
            }
        };
        if let Some(attempt) = attempt {
            let service = Arc::clone(self);
            self.tasks.spawn(
                "session.logout-cancel",
                crate::shared::tasks::TaskScope::Global,
                async move {
                    service.cancel_remote(&attempt).await;
                },
            );
        }
        let service = Arc::clone(self);
        let (done, result) = tokio::sync::oneshot::channel();
        self.tasks.spawn(
            "session.logout-cleanup",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let outcome = service.cleanup(epoch, CleanupMode::Logout(retry)).await;
                let _ = done.send(outcome);
            },
        );
        result.await.map_err(|_| DomainError::StorageFailed)?
    }

    pub(in crate::session) fn logout_scope(
        state: &State,
        input: LogoutInput,
    ) -> Result<AccountScope, DomainError> {
        if input.expected_session_id.is_some() && input.attempt_id.is_some() {
            return Err(DomainError::InvalidInput);
        }
        if let Some(active) = &state.active {
            let id = input
                .expected_session_id
                .ok_or(if input.attempt_id.is_some() {
                    DomainError::SessionChanged
                } else {
                    DomainError::InvalidInput
                })?;
            if id != active.snapshot.session_id {
                return Err(DomainError::SessionChanged);
            }
            return Ok(active.snapshot.account_scope.clone());
        }
        if let Some(attempt) = &state.attempt {
            if input
                .attempt_id
                .ok_or(if input.expected_session_id.is_some() {
                    DomainError::SessionChanged
                } else {
                    DomainError::InvalidInput
                })?
                != attempt.id
            {
                return Err(DomainError::SessionChanged);
            }
            return Ok(state
                .saving
                .clone()
                .unwrap_or_else(|| CREDENTIAL_SLOT.into()));
        }
        if input.expected_session_id.is_some() || input.attempt_id.is_some() {
            return Err(DomainError::SessionChanged);
        }
        if state.cleanup.is_some() {
            return Err(DomainError::StorageFailed);
        }
        Ok(CREDENTIAL_SLOT.into())
    }

    pub(in crate::session) async fn cleanup(
        &self,
        epoch: u64,
        mode: CleanupMode,
    ) -> Result<(), DomainError> {
        let _store = self.store_mutations.lock().await;
        self.cleanup_locked(epoch, mode).await
    }

    pub(in crate::session) async fn clear_before_save_locked(
        &self,
        epoch: u64,
    ) -> Result<(), DomainError> {
        if self.state().cleanup.is_none() {
            return Ok(());
        }
        self.cleanup_locked(epoch, CleanupMode::BeforeSave).await
    }

    pub(in crate::session) async fn cleanup_locked(
        &self,
        epoch: u64,
        mode: CleanupMode,
    ) -> Result<(), DomainError> {
        let retry = match mode {
            CleanupMode::Logout(revision) => revision,
            _ => None,
        };
        let (scope, protected) = {
            let state = self.state();
            if state.epoch != epoch {
                return Err(DomainError::SessionChanged);
            }
            let Some(cleanup) = &state.cleanup else {
                return if retry.is_some() {
                    Err(DomainError::SessionChanged)
                } else {
                    Ok(())
                };
            };
            let failure = cleanup.failure.as_ref().map(|failure| failure.revision);
            if retry != failure {
                return Err(if retry.is_some() {
                    DomainError::SessionChanged
                } else {
                    DomainError::StorageFailed
                });
            }
            (cleanup.scope.clone(), cleanup.protected)
        };
        let (cleared, deferred, protected) = match self.store.clear().await {
            Ok(()) => (
                self.store.remove_revocation().await.is_ok(),
                false,
                protected,
            ),
            Err(_) => {
                let protected = protected || self.store.write_revocation(&scope).await.is_ok();
                (false, protected, protected)
            }
        };
        let mut state = self.state();
        if state.epoch != epoch {
            return Err(DomainError::SessionChanged);
        }
        if cleared {
            let explicit = state
                .cleanup
                .as_ref()
                .is_some_and(|cleanup| cleanup.explicit_logout);
            state.cleanup = None;
            if explicit {
                state.signed_out_reason = Some(crate::session::SignedOutReason::ExplicitLogout);
            }
            state.publish();
            return Ok(());
        }
        let revision = state.revision + 1;
        let Some(cleanup) = state.cleanup.as_mut() else {
            return Err(DomainError::StorageFailed);
        };
        cleanup.protected = protected;
        let explicit = cleanup.explicit_logout;
        let notice = !deferred || matches!(mode, CleanupMode::Startup);
        cleanup.failure = notice.then_some(LogoutFailure {
            error: DomainError::StorageFailed,
            revision,
        });
        if deferred && matches!(mode, CleanupMode::Logout(_)) && explicit {
            state.signed_out_reason = Some(crate::session::SignedOutReason::ExplicitLogout);
        }
        state.publish();
        if deferred && matches!(mode, CleanupMode::Logout(_)) {
            Ok(())
        } else {
            Err(DomainError::StorageFailed)
        }
    }
}

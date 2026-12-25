//! Ports implemented by trash adapters.

use std::{future::Future, pin::Pin, sync::Arc};

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, EntryPhase},
    error::DomainError,
    session::AccountScope,
    trash::{EmptyOutcome, RestoreOutcome, TrashListQuery, TrashPage},
};

pub type TrashFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;
pub type TokenSource = Arc<dyn Fn() -> Option<String> + Send + Sync>;

pub trait TrashRemote: Send + Sync {
    fn move_to_trash<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>>;
    fn list_trash<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a TrashListQuery,
    ) -> TrashFuture<'a, TrashPage>;
    fn restore_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> TrashFuture<'a, RestoreOutcome>;
    fn delete_permanently<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>>;
    fn empty_trash<'a>(&'a self, account: &'a AccountScope) -> TrashFuture<'a, EmptyOutcome>;
    /// LC-35: read one entry by id and report its server completion phase.
    /// A provider that cannot tell the phase keeps the safe `Unknown` default
    /// so no permanent delete is authorized without a server answer.
    fn entry_phase<'a>(
        &'a self,
        _account: &'a AccountScope,
        _id: &'a EntryId,
    ) -> TrashFuture<'a, EntryPhase> {
        Box::pin(async { Ok(EntryPhase::Unknown) })
    }
}

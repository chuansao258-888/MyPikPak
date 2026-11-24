//! Ports implemented by trash adapters.

use std::{future::Future, pin::Pin, sync::Arc};

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId},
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
}

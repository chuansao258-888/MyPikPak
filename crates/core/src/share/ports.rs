use mypikpak_domain::{
    drive::{BatchItemResult, EntryId},
    error::DomainError,
    session::AccountScope,
    share::{
        CreatedShare, ResolveOutcome, ShareDetail, ShareExpiration, ShareId, ShareListPage,
        ShareListQuery,
    },
    time::CalendarDate,
};
use std::{future::Future, pin::Pin};
pub type ShareFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;

pub trait ShareClock: Send + Sync {
    fn today_local(&self) -> CalendarDate;
}

pub trait ShareRemote: Send + Sync {
    fn create<'a>(
        &'a self,
        a: &'a AccountScope,
        ids: &'a [EntryId],
        e: &'a ShareExpiration,
        password: bool,
    ) -> ShareFuture<'a, CreatedShare>;
    fn list<'a>(
        &'a self,
        a: &'a AccountScope,
        q: &'a ShareListQuery,
    ) -> ShareFuture<'a, ShareListPage>;
    fn get<'a>(&'a self, a: &'a AccountScope, id: &'a ShareId) -> ShareFuture<'a, ShareDetail>;
    fn update<'a>(
        &'a self,
        a: &'a AccountScope,
        id: &'a ShareId,
        e: &'a ShareExpiration,
    ) -> ShareFuture<'a, ShareDetail>;
    fn revoke<'a>(
        &'a self,
        a: &'a AccountScope,
        ids: &'a [ShareId],
    ) -> ShareFuture<'a, Vec<BatchItemResult>>;
    fn resolve<'a>(
        &'a self,
        a: &'a AccountScope,
        code: &'a str,
        pass: Option<&'a str>,
    ) -> ShareFuture<'a, ResolveOutcome>;
    fn save<'a>(
        &'a self,
        a: &'a AccountScope,
        code: &'a str,
        pass: Option<&'a str>,
        ids: &'a [String],
        target: Option<&'a EntryId>,
    ) -> ShareFuture<'a, Vec<BatchItemResult>>;
}

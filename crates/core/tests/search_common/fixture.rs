use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    search::{SearchRemote, SearchService},
    session::{LOGIN_OPERATION, LogoutInput, SessionService},
};
use mypikpak_domain::{
    error::DomainError::NetworkFailed,
    search::{SearchFilter, SearchIndexPhase},
    session::AccountScope,
};

use super::session::{Identity, TickClock};
use super::source::SpySource;
use super::store::MemStore;

pub const CATALOG: &str = include_str!("../../../../specs/providers/pikpak/catalog.json");

// ---------------------------------------------------------------- remote

#[derive(Default)]
struct SpyRemote {
    calls: AtomicUsize,
}

impl SearchRemote for SpyRemote {
    fn query_server_files<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
        _: Option<SearchFilter>,
        _: Option<&'a str>,
    ) -> mypikpak_core::search::SearchFuture<'a, mypikpak_domain::search::SearchPage> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async { Err(NetworkFailed) })
    }
}

// ---------------------------------------------------------------- fixture

pub struct Fixture {
    pub identity: Arc<Identity>,
    pub session: Arc<SessionService>,
    pub store: Arc<MemStore>,
    pub source: Arc<SpySource>,
    pub service: Arc<SearchService>,
}

impl Fixture {
    pub fn wired(search_query: bool) -> Self {
        Self::wired_with_display_store(search_query, None)
    }

    pub fn with_display_store(
        display_store: Arc<dyn mypikpak_core::drive::FolderDisplayStore>,
    ) -> Self {
        Self::wired_with_display_store(false, Some(display_store))
    }

    fn wired_with_display_store(
        search_query: bool,
        display_store: Option<Arc<dyn mypikpak_core::drive::FolderDisplayStore>>,
    ) -> Self {
        let mut wired = vec![
            (LOGIN_OPERATION, AdapterKind::Fake),
            ("drive.list.children", AdapterKind::Fake),
        ];
        if search_query {
            wired.push(("search.query", AdapterKind::Fake));
        }
        let capability = Arc::new(CapabilityService::new(CATALOG, &wired).unwrap());
        let identity = Arc::new(Identity::default());
        let session = Arc::new(SessionService::new(
            "search-test".into(),
            capability.clone(),
            Some(identity.clone()),
            identity.clone(),
        ));
        let store = Arc::new(MemStore::default());
        let source = Arc::new(SpySource::new());
        let remote: Option<Arc<dyn SearchRemote>> =
            search_query.then(|| Arc::new(SpyRemote::default()) as _);
        let mut service = SearchService::new(
            capability,
            session.clone(),
            Some(source.clone()),
            Some(store.clone()),
            remote,
            Arc::new(TickClock(AtomicUsize::new(0))),
        );
        if let Some(ds) = display_store {
            service = service.with_display_store(ds);
        }
        let service = Arc::new(service);
        Self {
            identity,
            session,
            store,
            source,
            service,
        }
    }

    pub fn new() -> Self {
        Self::wired(false)
    }

    pub async fn login(&self, account: &str) -> String {
        *self.identity.account.lock().unwrap() = account.into();
        let login = self.session.start_login().await.unwrap();
        self.session.run_login(&login.attempt_id).await;
        self.session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id
    }

    pub async fn logout(&self, id: &str) {
        self.session
            .logout(LogoutInput {
                expected_session_id: Some(id.into()),
                ..Default::default()
            })
            .await
            .ok();
    }

    pub async fn settled_build(&self, session_id: &str) -> SearchIndexPhase {
        let _ = self.service.clone().status(session_id).unwrap();
        // BA-10: activation/finalization now waits on the blocking pool, so a
        // bounded real-time wait is required; a fixed yield count can expire
        // before the builder task is woken under parallel test load.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let status = self.service.clone().status(session_id).unwrap();
            if status.phase != SearchIndexPhase::Building {
                return status.phase;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "build did not settle"
            );
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    }

    pub async fn drain(&self) {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
    }
}

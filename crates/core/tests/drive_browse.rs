#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::{Arc, Mutex};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{DriveFuture, DriveRemote, DriveService, GET_OPERATION, LIST_OPERATION},
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, LogoutInput, PortResult,
        SessionService, StoredCredential,
    },
};
use mypikpak_domain::{
    drive::{
        DriveEntryDetail, DriveListQuery, DrivePage, EntryId, FilterCategory, SortDirection,
        SortField,
    },
    error::DomainError::{self, *},
    session::{AccountScope, AttemptId},
};
use tokio::sync::oneshot;

#[derive(Default)]
struct Identity {
    account: Mutex<String>,
}

impl Identity {
    fn credentials(&self) -> StoredCredential {
        let account = self.account.lock().unwrap().clone();
        StoredCredential {
            account_scope: account.clone(),
            account_label: account,
            access_token: "fake".into(),
            refresh_token: "fake".into(),
        }
    }
}

impl AuthRemote for Identity {
    fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        Box::pin(async {
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async {}),
            })
        })
    }
    fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credentials()) })
    }
    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn refresh_tokens<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credentials()) })
    }
    fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

impl CredentialStore for Identity {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        Box::pin(async { Ok(None) })
    }
    fn save<'a>(&'a self, _: &'a StoredCredential) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn clear(&self) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
        Box::pin(async { Ok(None) })
    }
    fn write_revocation<'a>(&'a self, _: &'a AccountScope) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn remove_revocation(&self) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

type Gate = (oneshot::Sender<()>, oneshot::Receiver<()>);

#[derive(Default)]
struct Spy {
    calls: Mutex<Vec<(AccountScope, DriveListQuery)>>,
    gate: Mutex<Option<Gate>>,
    outcome: Mutex<Option<Result<Option<String>, DomainError>>>,
}

impl Spy {
    fn next(&self, result: Result<Option<String>, DomainError>) {
        *self.outcome.lock().unwrap() = Some(result);
    }

    fn pause(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered, observed) = oneshot::channel();
        let (release, resumed) = oneshot::channel();
        *self.gate.lock().unwrap() = Some((entered, resumed));
        (observed, release)
    }

    fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl DriveRemote for Spy {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push((account.clone(), query.clone()));
            let gate = self.gate.lock().unwrap().take();
            let cursor = self.outcome.lock().unwrap().take().unwrap_or_else(|| {
                let next = query
                    .cursor
                    .as_deref()
                    .unwrap_or("0")
                    .parse::<u32>()
                    .unwrap()
                    + 1;
                Ok(Some(next.to_string()))
            });
            if let Some((entered, release)) = gate {
                entered.send(()).unwrap();
                release.await.unwrap();
            }
            Ok(DrivePage {
                items: vec![],
                next_cursor: cursor?,
            })
        })
    }
    fn get_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async { Err(DriveNotFound) })
    }
}

struct Fixture {
    identity: Arc<Identity>,
    session: Arc<SessionService>,
    drive: Arc<DriveService>,
    spy: Arc<Spy>,
}

impl Fixture {
    fn new(drive_enabled: bool) -> Self {
        let mut wired = vec![(LOGIN_OPERATION, AdapterKind::Fake)];
        if drive_enabled {
            wired.extend([
                (LIST_OPERATION, AdapterKind::Fake),
                (GET_OPERATION, AdapterKind::Fake),
            ]);
        }
        let capabilities = Arc::new(
            CapabilityService::new(
                include_str!("../../../specs/providers/pikpak/catalog.json"),
                &wired,
            )
            .unwrap(),
        );
        let identity = Arc::new(Identity::default());
        let session = Arc::new(SessionService::new(
            "drive-test".into(),
            capabilities.clone(),
            Some(identity.clone()),
            identity.clone(),
        ));
        let spy = Arc::new(Spy::default());
        let drive = Arc::new(DriveService::new(
            capabilities,
            session.clone(),
            Some(spy.clone()),
        ));
        Self {
            identity,
            session,
            drive,
            spy,
        }
    }

    async fn login(&self, account: &str) -> String {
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

    async fn logout(&self, id: &str) {
        self.session
            .logout(LogoutInput {
                expected_session_id: Some(id.into()),
                ..Default::default()
            })
            .await
            .unwrap();
    }

    async fn head(&self, id: &str) -> String {
        self.drive
            .list_directory(id, DriveListQuery::default())
            .await
            .unwrap()
            .next_cursor
            .unwrap()
    }
}

fn tail(cursor: &str) -> DriveListQuery {
    DriveListQuery {
        cursor: Some(cursor.into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn capability_input_and_session_rejections_do_not_call_drive() {
    let disabled = Fixture::new(false);
    assert_eq!(
        disabled
            .drive
            .list_directory("x", DriveListQuery::default())
            .await,
        Err(UnsupportedCapability)
    );
    assert_eq!(disabled.spy.count(), 0);

    let f = Fixture::new(true);
    assert_eq!(
        f.drive
            .list_directory("not-committed", DriveListQuery::default())
            .await,
        Err(SessionChanged)
    );
    let id = f.login("A").await;
    assert_eq!(
        f.drive
            .list_directory("old", DriveListQuery::default())
            .await,
        Err(SessionChanged)
    );
    let base = f.head(&id).await;
    assert_eq!(
        f.spy.calls.lock().unwrap()[0],
        ("A".into(), DriveListQuery::default())
    );
    let wrong = [
        tail("unknown"),
        tail(&format!("{base}x")),
        DriveListQuery {
            parent_id: Some(EntryId("folder".into())),
            ..tail(&base)
        },
        DriveListQuery {
            filter_category: FilterCategory::Folder,
            ..tail(&base)
        },
        DriveListQuery {
            sort_field: SortField::SizeBytes,
            ..tail(&base)
        },
        DriveListQuery {
            sort_direction: SortDirection::Asc,
            ..tail(&base)
        },
        DriveListQuery {
            folders_first: false,
            ..tail(&base)
        },
        DriveListQuery {
            filter_category: FilterCategory::File,
            ..tail(&base)
        },
        DriveListQuery {
            filter_category: FilterCategory::Video,
            parent_id: Some(EntryId("folder".into())),
            ..tail(&base)
        },
    ];
    for query in wrong {
        assert_eq!(f.drive.list_directory(&id, query).await, Err(InvalidInput));
    }
    assert_eq!(f.spy.count(), 1);
    f.logout(&id).await;
    let new_id = f.login("B").await;
    assert_eq!(
        f.drive.list_directory(&new_id, tail(&base)).await,
        Err(InvalidInput)
    );
    assert_eq!(f.spy.count(), 1);
}

#[tokio::test]
async fn failed_continuation_is_retryable_and_repeat_reference_is_stable() {
    let f = Fixture::new(true);
    let id = f.login("A").await;
    let cursor = f.head(&id).await;
    f.spy.next(Err(DriveTimeout));
    assert_eq!(
        f.drive.list_directory(&id, tail(&cursor)).await,
        Err(DriveTimeout)
    );
    f.spy.next(Ok(Some("1".into())));
    let result = f.drive.list_directory(&id, tail(&cursor)).await.unwrap();
    assert_eq!(result.next_cursor, Some(cursor.clone()));
    assert_eq!(
        f.spy.calls.lock().unwrap()[2].1.cursor.as_deref(),
        Some("1")
    );
    for malformed in [String::new(), "界".repeat(1366)] {
        f.spy.next(Ok(Some(malformed)));
        assert_eq!(
            f.drive.list_directory(&id, tail(&cursor)).await,
            Err(DriveInvalidResponse)
        );
    }
    f.session.refresh_active_session(&id).await.unwrap();
    f.spy.next(Ok(None));
    assert_eq!(
        f.drive
            .list_directory(&id, tail(&cursor))
            .await
            .unwrap()
            .next_cursor,
        None
    );
}

#[tokio::test]
async fn provider_settlement_respects_eviction_and_session_priority() {
    for (evict, switch, fail) in [
        (true, false, false),
        (true, true, false),
        (false, true, true),
    ] {
        let f = Fixture::new(true);
        let id = f.login("A").await;
        let cursor = f.head(&id).await;
        let (entered, release) = f.spy.pause();
        if fail {
            f.spy.next(Err(NetworkFailed));
        }
        let drive = f.drive.clone();
        let pending_id = id.clone();
        let query = tail(&cursor);
        let pending = tokio::spawn(async move { drive.list_directory(&pending_id, query).await });
        entered.await.unwrap();
        if evict {
            for _ in 0..16 {
                assert_ne!(f.head(&id).await, cursor);
            }
        }
        let live_id = if switch {
            f.logout(&id).await;
            let b = f.login("B").await;
            f.logout(&b).await;
            f.login("A").await
        } else {
            id.clone()
        };
        release.send(()).unwrap();
        assert_eq!(
            pending.await.unwrap(),
            Err(if switch { SessionChanged } else { InvalidInput })
        );
        let calls = f.spy.count();
        assert_eq!(
            f.drive.list_directory(&live_id, tail(&cursor)).await,
            Err(InvalidInput)
        );
        assert_eq!(f.spy.count(), calls);
    }
}

#[tokio::test]
async fn limits_distinct_upstream_cursors_per_chain() {
    let f = Fixture::new(true);
    let id = f.login("A").await;
    let mut cursor = f.head(&id).await;
    for _ in 1..4096 {
        cursor = f
            .drive
            .list_directory(&id, tail(&cursor))
            .await
            .unwrap()
            .next_cursor
            .unwrap();
    }
    assert_eq!(
        f.drive.list_directory(&id, tail(&cursor)).await,
        Err(DrivePaginationLimit)
    );
    let calls = f.spy.count();
    assert_eq!(
        f.drive.list_directory(&id, tail(&cursor)).await,
        Err(DrivePaginationLimit)
    );
    assert_eq!(f.spy.count(), calls);
    assert_ne!(f.head(&id).await, cursor);
}

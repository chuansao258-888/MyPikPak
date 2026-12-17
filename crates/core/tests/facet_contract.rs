#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{
        DriveFuture, DriveRemote, DriveService, FACET_OPERATION, GET_OPERATION, LIST_OPERATION,
    },
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, LogoutInput,
        SessionService, StoredCredential,
    },
};
use mypikpak_domain::{
    drive::{
        DriveAncestor, DriveEntry, DriveEntryDetail, DriveFacet, DriveFacetQuery, DriveListQuery,
        DrivePage, EntryCategory, EntryId, EntryKind, FilterCategory, FolderCreateOutcome,
        FolderStats, SortDirection, SortField,
    },
    error::DomainError::*,
    session::{AccountScope, AttemptId},
};

const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");

#[derive(Default)]
struct Identity {
    account: Mutex<String>,
}

impl Identity {
    fn credentials(&self) -> StoredCredential {
        let account = self.identity_account();
        StoredCredential {
            account_scope: account.clone(),
            account_label: account,
            access_token: "fake".into(),
            refresh_token: "fake".into(),
        }
    }
    fn identity_account(&self) -> String {
        self.account.lock().unwrap().clone()
    }
}

impl AuthRemote for Identity {
    fn begin_login<'a>(
        &'a self,
        _: &'a AttemptId,
    ) -> mypikpak_core::session::PortResult<'a, AuthLaunchTicket> {
        Box::pin(async {
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async {}),
            })
        })
    }
    fn verify_login<'a>(
        &'a self,
        _: &'a AttemptId,
    ) -> mypikpak_core::session::PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credentials()) })
    }
    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> mypikpak_core::session::PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn refresh_tokens<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
    ) -> mypikpak_core::session::PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credentials()) })
    }
    fn revoke_tokens<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
    ) -> mypikpak_core::session::PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

impl CredentialStore for Identity {
    fn load(&self) -> mypikpak_core::session::PortResult<'_, Option<StoredCredential>> {
        Box::pin(async { Ok(None) })
    }
    fn save(&self, _: &StoredCredential) -> mypikpak_core::session::PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn clear(&self) -> mypikpak_core::session::PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn read_revocation(&self) -> mypikpak_core::session::PortResult<'_, Option<AccountScope>> {
        Box::pin(async { Ok(None) })
    }
    fn write_revocation<'a>(
        &'a self,
        _: &'a AccountScope,
    ) -> mypikpak_core::session::PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn remove_revocation(&self) -> mypikpak_core::session::PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

fn entry(id: &str, name: &str, starred: bool, modified: &str) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(id.into()),
        name: name.into(),
        kind: EntryKind::File,
        category: EntryCategory::Video,
        size_bytes: Some(10),
        content_hash: None,
        modified_at: Some(modified.into()),
        created_at: Some(modified.into()),
        starred,
    }
}

#[derive(Default)]
struct Spy {
    calls: AtomicUsize,
    /// upstream cursor stream: pages keyed by facet request cursor number
    total: usize,
    width: usize,
    duplicate_tail: bool,
    empty: bool,
    last_query: Mutex<Option<DriveFacetQuery>>,
    directory_calls: AtomicUsize,
}

impl DriveRemote for Spy {
    fn list_directory<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.directory_calls.fetch_add(1, Relaxed);
        Box::pin(async {
            Ok(DrivePage {
                items: Vec::new(),
                next_cursor: None,
            })
        })
    }

    fn list_facet<'a>(
        &'a self,
        _: &'a AccountScope,
        query: &'a DriveFacetQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.calls.fetch_add(1, Relaxed);
        *self.last_query.lock().unwrap() = Some(DriveFacetQuery {
            facet: query.facet,
            filter_category: query.filter_category,
            sort_field: query.sort_field,
            sort_direction: query.sort_direction,
            cursor: query.cursor.clone(),
        });
        let offset = query
            .cursor
            .as_deref()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let total = if self.empty { 0 } else { self.total };
        let end = offset + self.width;
        let items: Vec<DriveEntry> = if self.empty {
            Vec::new()
        } else {
            (offset..end.min(total))
                .map(|index| {
                    entry(
                        &format!("f-{index:02}"),
                        &format!("文件 {index:02}"),
                        query.facet == DriveFacet::Starred,
                        &format!("2026-11-{:02}T00:00:00Z", 28 - index % 28),
                    )
                })
                .collect()
        };
        let next = if self.duplicate_tail && offset > 0 {
            Some(offset.to_string())
        } else if end < total {
            Some(end.to_string())
        } else {
            None
        };
        Box::pin(async move {
            Ok(DrivePage {
                items,
                next_cursor: next,
            })
        })
    }

    fn get_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async move {
            Ok(DriveEntryDetail {
                entry: entry(&id.0, "x", false, "2026-11-01T00:00:00Z"),
                location_path: vec![DriveAncestor {
                    id: None,
                    name: "全部文件".into(),
                }],
                created_at: None,
                folder_stats: Some(FolderStats {
                    folder_count: 0,
                    file_count: 0,
                    total_size_bytes: 0,
                    partial: false,
                }),
                add_source: None,
                source_link: None,
            })
        })
    }

    fn create_folder<'a>(
        &'a self,
        _: &'a AccountScope,
        _: Option<&'a EntryId>,
        _: &'a str,
    ) -> DriveFuture<'a, FolderCreateOutcome> {
        Box::pin(async { Err(UnsupportedCapability) })
    }
    fn rename_entry<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a EntryId,
        _: &'a str,
    ) -> DriveFuture<'a, mypikpak_domain::drive::RenameOutcome> {
        Box::pin(async { Err(UnsupportedCapability) })
    }
    fn set_starred<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a [EntryId],
        _: bool,
    ) -> DriveFuture<'a, Vec<mypikpak_domain::drive::BatchItemResult>> {
        Box::pin(async { Err(UnsupportedCapability) })
    }
    fn move_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<mypikpak_domain::drive::BatchItemResult>> {
        Box::pin(async { Err(UnsupportedCapability) })
    }
    fn copy_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<mypikpak_domain::drive::BatchItemResult>> {
        Box::pin(async { Err(UnsupportedCapability) })
    }
}

struct Fixture {
    identity: Arc<Identity>,
    session: Arc<SessionService>,
    drive: Arc<DriveService>,
    spy: Arc<Spy>,
}

impl Fixture {
    fn new(facet_wired: bool, spy: Spy) -> Self {
        let mut wired = vec![(LOGIN_OPERATION, AdapterKind::Fake)];
        if facet_wired {
            wired.extend([
                (LIST_OPERATION, AdapterKind::Fake),
                (FACET_OPERATION, AdapterKind::Fake),
                (GET_OPERATION, AdapterKind::Fake),
            ]);
        }
        let capability = Arc::new(CapabilityService::new(CATALOG, &wired).unwrap());
        let identity = Arc::new(Identity::default());
        let session = Arc::new(SessionService::new(
            "facet-test".into(),
            capability.clone(),
            Some(identity.clone()),
            identity.clone(),
        ));
        let spy = Arc::new(spy);
        let drive = Arc::new(DriveService::new(
            capability,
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
            .ok();
    }

    fn recent(&self, _session: &str, cursor: Option<&str>) -> DriveFacetQuery {
        DriveFacetQuery {
            facet: DriveFacet::Recent,
            filter_category: FilterCategory::All,
            sort_field: SortField::ModifiedAt,
            sort_direction: SortDirection::Desc,
            cursor: cursor.map(str::to_owned),
        }
    }
}

#[tokio::test]
async fn facets_are_read_only_gated_and_never_touch_directory_listing() {
    let off = Fixture::new(false, Spy::default());
    let session = off.login("synthetic-a").await;
    assert_eq!(
        off.drive
            .list_facet(&session, off.recent(&session, None))
            .await,
        Err(UnsupportedCapability)
    );
    assert_eq!(off.spy.calls.load(Relaxed), 0);

    let on = Fixture::new(
        true,
        Spy {
            total: 4,
            width: 4,
            ..Spy::default()
        },
    );
    let session = on.login("synthetic-a").await;
    let page = on
        .drive
        .list_facet(&session, on.recent(&session, None))
        .await
        .unwrap();
    assert_eq!(page.items.len(), 4);
    assert!(page.next_cursor.is_none());
    assert_eq!(
        on.spy.directory_calls.load(Relaxed),
        0,
        "facets never reuse the directory path"
    );
}

#[tokio::test]
async fn facet_cursor_chains_bind_filter_and_sort_and_reject_foreign_cursors() {
    eprintln!("step: fixture");
    let fixture = Fixture::new(
        true,
        Spy {
            total: 20,
            width: 8,
            ..Spy::default()
        },
    );
    let session = fixture.login("synthetic-a").await;
    eprintln!("step: logged-in");
    let first = fixture
        .drive
        .list_facet(&session, fixture.recent(&session, None))
        .await
        .unwrap();
    eprintln!("step: first-page");
    let cursor = first.next_cursor.clone().unwrap();
    // Continuation resolves to the upstream cursor and keeps facet semantics.
    let second = fixture
        .drive
        .list_facet(&session, fixture.recent(&session, Some(&cursor)))
        .await
        .unwrap();
    assert_eq!(second.items.len(), 8);
    {
        let last = fixture.spy.last_query.lock().unwrap();
        assert_eq!(last.as_ref().unwrap().cursor.as_deref(), Some("8"));
        assert_eq!(last.as_ref().unwrap().facet, DriveFacet::Recent);
    }
    void(second);

    // A cursor issued for a different filter is foreign input.
    let filtered = || DriveFacetQuery {
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::Video,
        ..fixture.recent(&session, None)
    };
    assert_eq!(
        fixture
            .drive
            .list_facet(&session, filtered())
            .await
            .map(|page| page.items.len()),
        Ok(8)
    );
    let mixed = DriveFacetQuery {
        cursor: Some(cursor.clone()),
        ..filtered()
    };
    assert_eq!(
        fixture.drive.list_facet(&session, mixed).await,
        Err(InvalidInput)
    );

    // Star cursors never continue recent chains (separate facet binding).
    let starred = DriveFacetQuery {
        facet: DriveFacet::Starred,
        cursor: Some(cursor),
        ..filtered()
    };
    assert_eq!(
        fixture.drive.list_facet(&session, starred).await,
        Err(InvalidInput)
    );
}

#[tokio::test]
async fn session_switch_clears_facet_chains_and_stale_pages_stop_on_duplicates() {
    let fixture = Fixture::new(
        true,
        Spy {
            total: 20,
            width: 8,
            duplicate_tail: true,
            ..Spy::default()
        },
    );
    let session = fixture.login("synthetic-a").await;
    let first = fixture
        .drive
        .list_facet(&session, fixture.recent(&session, None))
        .await
        .unwrap();
    let cursor = first.next_cursor.unwrap();
    eprintln!("step: before-continue");
    let second = fixture
        .drive
        .list_facet(&session, fixture.recent(&session, Some(&cursor)))
        .await
        .unwrap();
    eprintln!("step: continued");
    // FE-D10 duplicate upstream cursor: the client reference repeats, letting
    // the UI stop appending instead of looping.
    assert_eq!(second.next_cursor, Some(cursor.clone()));

    // New session (logout + login) drops every chain (M7-D01 fencing).
    fixture.logout(&session).await;
    let session_b = fixture.login("synthetic-a").await;
    assert_eq!(
        fixture
            .drive
            .list_facet(&session_b, fixture.recent(&session_b, Some(&cursor)))
            .await,
        Err(InvalidInput)
    );
}

#[tokio::test]
async fn facet_input_validation_empty_pages_and_empty_facets_are_distinguished() {
    let fixture = Fixture::new(
        true,
        Spy {
            total: 3,
            width: 8,
            ..Spy::default()
        },
    );
    let session = fixture.login("synthetic-a").await;
    assert_eq!(
        fixture
            .drive
            .list_facet(
                &session,
                DriveFacetQuery {
                    cursor: Some("  ".into()),
                    ..fixture.recent(&session, None)
                }
            )
            .await,
        Err(InvalidInput)
    );
    let page = fixture
        .drive
        .list_facet(&session, fixture.recent(&session, None))
        .await
        .unwrap();
    assert_eq!(page.items.len(), 3);
    assert!(page.next_cursor.is_none());

    // Legal empty facet (nothing starred) is an empty page, not an error.
    let empty = Fixture::new(
        true,
        Spy {
            empty: true,
            width: 8,
            ..Spy::default()
        },
    );
    let session = empty.login("synthetic-a").await;
    let page = empty
        .drive
        .list_facet(
            &session,
            DriveFacetQuery {
                facet: DriveFacet::Starred,
                ..empty.recent(&session, None)
            },
        )
        .await
        .unwrap();
    assert_eq!(
        page,
        DrivePage {
            items: Vec::new(),
            next_cursor: None
        }
    );
}

fn void(_: DrivePage) {}

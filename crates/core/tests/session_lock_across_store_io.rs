#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! BA-09 (STU-B01..B06): collection and pin services must release the
//! `SessionService` state mutex before they call into the store. The store
//! fakes here prove it from another thread: a store call that tries to read
//! the session would deadlock if a guard were still held.

#[allow(unused_imports, dead_code)]
mod session_common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use mypikpak_core::{
    collections::{
        CollectionItemsStore, CollectionService, CollectionSnapshotStore, CollectionTreeStore,
        works::{EmptyWorkProgressSource, WorkRead, WorkStore},
    },
    drive::{LocalPinService, LocalPinStore},
    session::SessionService,
};
use mypikpak_domain::{
    collections::{
        CollectionDeletePreview, CollectionItem, CollectionMembership, CollectionNode,
        DeletedCollectionSnapshot,
    },
    drive::LocalPin,
    error::DomainError,
};
use session_common::{Fixture, login};

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Proves the session state mutex is free while a store call runs.
struct LockProbe {
    session: Arc<SessionService>,
    session_id: String,
    saw_free_lock: AtomicBool,
    calls: AtomicUsize,
}

impl LockProbe {
    fn new(session: Arc<SessionService>, session_id: String) -> Self {
        Self {
            session,
            session_id,
            saw_free_lock: AtomicBool::new(false),
            calls: AtomicUsize::new(0),
        }
    }

    fn run(&self, account: &str) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        let session = Arc::clone(&self.session);
        let session_id = self.session_id.clone();
        let expected = account.to_owned();
        std::thread::spawn(move || {
            let observed = session.committed_account(&session_id).ok();
            let _ = tx.send(observed.as_deref() == Some(expected.as_str()));
        });
        // On a regression the probe thread stays blocked on the session mutex;
        // the timeout reports it instead of hanging the test.
        let free = rx.recv_timeout(PROBE_TIMEOUT).unwrap_or(false);
        self.saw_free_lock.store(free, Ordering::SeqCst);
    }
}

struct ProbeCollectionStore(Arc<LockProbe>);

impl CollectionTreeStore for ProbeCollectionStore {
    fn list_tree(&self, account: &str) -> Result<Vec<CollectionNode>, DomainError> {
        self.0.run(account);
        Ok(Vec::new())
    }

    fn create(
        &self,
        _account: &str,
        _parent_id: Option<&str>,
        _name: &str,
        _now_ms: i64,
    ) -> Result<CollectionNode, DomainError> {
        unimplemented!()
    }

    fn rename(
        &self,
        _account: &str,
        _collection_id: &str,
        _name: &str,
        _now_ms: i64,
    ) -> Result<CollectionNode, DomainError> {
        unimplemented!()
    }

    fn move_collection(
        &self,
        _account: &str,
        _collection_id: &str,
        _new_parent_id: Option<&str>,
        _before_id: Option<&str>,
    ) -> Result<(), DomainError> {
        unimplemented!()
    }
}

impl CollectionSnapshotStore for ProbeCollectionStore {
    fn delete(
        &self,
        _account: &str,
        _collection_id: &str,
    ) -> Result<DeletedCollectionSnapshot, DomainError> {
        unimplemented!()
    }

    fn restore(
        &self,
        _account: &str,
        _snapshot: DeletedCollectionSnapshot,
    ) -> Result<(), DomainError> {
        unimplemented!()
    }

    fn delete_preview(
        &self,
        _account: &str,
        _collection_id: &str,
    ) -> Result<CollectionDeletePreview, DomainError> {
        unimplemented!()
    }
}

impl CollectionItemsStore for ProbeCollectionStore {
    fn list_items(
        &self,
        _account: &str,
        _collection_id: &str,
        _include_descendants: bool,
    ) -> Result<Vec<CollectionItem>, DomainError> {
        unimplemented!()
    }

    fn set_memberships(
        &self,
        _account: &str,
        _entry_ids: &[String],
        _add_collection_ids: &[String],
        _remove_collection_ids: &[String],
        _now_ms: i64,
    ) -> Result<(), DomainError> {
        unimplemented!()
    }

    fn remove_items(
        &self,
        _account: &str,
        _collection_id: &str,
        _entry_ids: &[String],
    ) -> Result<(), DomainError> {
        unimplemented!()
    }

    fn entry_memberships(
        &self,
        _account: &str,
        _entry_ids: &[String],
    ) -> Result<Vec<CollectionMembership>, DomainError> {
        unimplemented!()
    }

    fn purge_entries(&self, _account: &str, _entry_ids: &[String]) -> Result<(), DomainError> {
        unimplemented!()
    }
}

impl WorkStore for ProbeCollectionStore {
    fn read_works(
        &self,
        _account: &str,
        _folder_ids: &[String],
        _detail: bool,
    ) -> Result<Vec<WorkRead>, DomainError> {
        unimplemented!()
    }

    fn set_manual_cover(
        &self,
        _account: &str,
        _folder_id: &str,
        _image_id: Option<&str>,
    ) -> Result<(), DomainError> {
        unimplemented!()
    }
}

struct ProbePinStore(Arc<LockProbe>);

impl LocalPinStore for ProbePinStore {
    fn list(&self, account: &str) -> Result<Vec<LocalPin>, DomainError> {
        self.0.run(account);
        Ok(Vec::new())
    }

    fn apply_defaults(
        &self,
        _account: &str,
    ) -> Result<mypikpak_core::drive::DefaultPins, DomainError> {
        unimplemented!()
    }

    fn pin(&self, _account: &str, _pin: &LocalPin) -> Result<(), DomainError> {
        unimplemented!()
    }

    fn unpin(&self, _account: &str, _entry_id: &str) -> Result<(), DomainError> {
        unimplemented!()
    }

    fn rename(&self, _account: &str, _entry_id: &str, _name: &str) -> Result<(), DomainError> {
        unimplemented!()
    }

    fn move_to(
        &self,
        _account: &str,
        _entry_id: &str,
        _parent_id: Option<&str>,
    ) -> Result<(), DomainError> {
        unimplemented!()
    }
}

fn probe_after(probe: &LockProbe) -> bool {
    assert_eq!(
        probe.calls.load(Ordering::SeqCst),
        1,
        "the store call must have run"
    );
    probe.saw_free_lock.load(Ordering::SeqCst)
}

#[tokio::test]
async fn collections_and_pins_do_not_hold_session_lock_across_store_io() {
    let fixture = Fixture::default();
    let session = fixture.build("session-lock-test");
    let expected_session_id = login(&fixture, &session, "account-lock").await;

    let collection_probe = Arc::new(LockProbe::new(
        Arc::clone(&session),
        expected_session_id.clone(),
    ));
    let collections = CollectionService::new(
        Arc::clone(&session),
        Arc::new(ProbeCollectionStore(Arc::clone(&collection_probe))),
        Arc::new(EmptyWorkProgressSource),
    );

    collections
        .list_tree(&expected_session_id)
        .expect("collection read completes");
    assert!(
        probe_after(&collection_probe),
        "BA-09: CollectionService must not hold the session state lock across store I/O"
    );

    let pin_probe = Arc::new(LockProbe::new(
        Arc::clone(&session),
        expected_session_id.clone(),
    ));
    let pins = LocalPinService::new(
        Arc::clone(&session),
        Arc::new(ProbePinStore(Arc::clone(&pin_probe))),
    );

    pins.list(&expected_session_id).expect("pin read completes");
    assert!(
        probe_after(&pin_probe),
        "BA-09: LocalPinService must not hold the session state lock across store I/O"
    );
}

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

#[allow(dead_code, unused_imports)]
mod session_common;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use mypikpak_core::drive::{LocalPinService, LocalPinStore};
use mypikpak_domain::{drive::LocalPin, error::DomainError};
use session_common::{Fixture, login, logout_session};

#[derive(Default)]
struct CountingStore {
    list_calls: AtomicUsize,
    apply_calls: AtomicUsize,
}

impl LocalPinStore for CountingStore {
    fn list(&self, _account: &str) -> Result<Vec<LocalPin>, DomainError> {
        self.list_calls.fetch_add(1, Ordering::SeqCst);
        Ok(Vec::new())
    }

    fn apply_defaults(
        &self,
        _account: &str,
    ) -> Result<mypikpak_core::drive::DefaultPins, DomainError> {
        self.apply_calls.fetch_add(1, Ordering::SeqCst);
        Ok(mypikpak_core::drive::DefaultPins {
            changed: true,
            pending: false,
        })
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

struct GateStore {
    apply_calls: Arc<AtomicUsize>,
    entered: Mutex<Option<mpsc::Sender<()>>>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
}

impl LocalPinStore for GateStore {
    fn list(&self, _account: &str) -> Result<Vec<LocalPin>, DomainError> {
        Ok(Vec::new())
    }

    fn apply_defaults(
        &self,
        _account: &str,
    ) -> Result<mypikpak_core::drive::DefaultPins, DomainError> {
        self.apply_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(entered) = self.entered.lock().unwrap().take() {
            let _ = entered.send(());
        }
        if let Some(release) = self.release.lock().unwrap().take() {
            let _ = release.recv_timeout(Duration::from_secs(5));
        }
        Ok(mypikpak_core::drive::DefaultPins {
            changed: true,
            pending: false,
        })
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

#[tokio::test]
async fn lc113_the_list_never_writes() {
    let fixture = Fixture::default();
    let session = fixture.build("lc113-list");
    let session_id = login(&fixture, &session, "account-list").await;
    let store = Arc::new(CountingStore::default());
    let service = LocalPinService::new(session, store.clone());

    assert!(service.list(&session_id).unwrap().is_empty());
    assert_eq!(store.list_calls.load(Ordering::SeqCst), 1);
    assert_eq!(store.apply_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn lc113_the_session_is_fenced() {
    let fixture = Fixture::default();
    let session = fixture.build("lc113-fenced");
    let session_id = login(&fixture, &session, "account-fenced").await;
    let apply_calls = Arc::new(AtomicUsize::new(0));
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let store = Arc::new(GateStore {
        apply_calls: apply_calls.clone(),
        entered: Mutex::new(Some(entered_tx)),
        release: Mutex::new(Some(release_rx)),
    });
    let service = Arc::new(LocalPinService::new(session.clone(), store));
    let task_service = service.clone();
    let expected = session_id.clone();
    let task = tokio::task::spawn_blocking(move || task_service.apply_defaults(&expected));

    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the store call starts");
    session.logout(logout_session(&session_id)).await.unwrap();
    release_tx.send(()).unwrap();

    assert_eq!(
        task.await.unwrap(),
        Err(DomainError::SessionChanged),
        "a session change during the store call must reject the answer"
    );
    assert_eq!(apply_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        service.apply_defaults(&session_id),
        Err(DomainError::SessionChanged),
        "a stale session must not reach the store"
    );
    assert_eq!(apply_calls.load(Ordering::SeqCst), 1);
}

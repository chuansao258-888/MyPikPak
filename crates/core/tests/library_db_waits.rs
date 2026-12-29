#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! QR-W2: library store writes run on the blocking pool keyed by the account
//! captured under the session lock, and the session lock is re-checked after.

#[path = "session_common/mod.rs"]
#[allow(dead_code, unused_imports)]
mod session_common;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use mypikpak_core::{
    library::{
        LibraryService, LibraryStore,
        ports::{
            CoverHints, LibraryFuture, MainVideo, NfoContentReader, NfoItem, SubtitleJob,
            SubtitleJobUpdate, SyncStats, WorksPage,
        },
    },
    playback::TextBytes,
};
use mypikpak_domain::{
    error::DomainError,
    library::{
        EntityPage, EntitySort, FacetFilter, FacetValue, LibraryRoot, NfoMetadata, TagDeleteResult,
        TagEditResult, TagRenameResult, WorkDetail, WorkSort, WriteOp,
    },
};
use session_common::{Fixture, login, logout_session};

struct WriteGate {
    entered: std::sync::mpsc::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
}

type AccountRows = HashMap<String, Vec<(String, Option<String>)>>;

#[derive(Default)]
struct FakeLibraryStore {
    pending: Mutex<Vec<NfoItem>>,
    rows: Mutex<AccountRows>,
    gate: Mutex<Option<WriteGate>>,
    manual_codes: Mutex<Vec<(String, Option<String>)>>,
}

impl FakeLibraryStore {
    fn seed_row(&self, account: &str, folder: &str, title: &str) {
        self.rows
            .lock()
            .unwrap()
            .entry(account.to_owned())
            .or_default()
            .push((folder.to_owned(), Some(title.to_owned())));
    }

    fn rows_for(&self, account: &str) -> Vec<(String, Option<String>)> {
        self.rows
            .lock()
            .unwrap()
            .get(account)
            .cloned()
            .unwrap_or_default()
    }
}

impl LibraryStore for FakeLibraryStore {
    fn now_ms(&self) -> i64 {
        1
    }
    fn roots(&self, _: &str) -> Result<Vec<LibraryRoot>, DomainError> {
        unimplemented!()
    }
    fn import_roots(
        &self,
        _: &str,
        _: &[String],
        _: i64,
    ) -> Result<(usize, usize, usize), DomainError> {
        unimplemented!()
    }
    fn remove_root(&self, _: &str, _: &str) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn roots_contains(&self, _: &str, _: &[String]) -> Result<Vec<String>, DomainError> {
        unimplemented!()
    }
    fn merge_count(&self, _: &str, _: &[String]) -> Result<u32, DomainError> {
        unimplemented!()
    }
    fn works_page(
        &self,
        _: &str,
        _: &FacetFilter,
        _: WorkSort,
        _: Option<&str>,
        _: u32,
    ) -> Result<WorksPage, DomainError> {
        unimplemented!()
    }
    fn facets(
        &self,
        _: &str,
        _: &FacetFilter,
        _: &str,
        _: Option<&str>,
        _: u32,
    ) -> Result<Vec<FacetValue>, DomainError> {
        unimplemented!()
    }
    fn entities_page(
        &self,
        _: &str,
        _: &str,
        _: EntitySort,
        _: Option<&str>,
        _: Option<&str>,
        _: u32,
    ) -> Result<EntityPage, DomainError> {
        unimplemented!()
    }
    fn work_detail(&self, _: &str, _: &str) -> Result<WorkDetail, DomainError> {
        unimplemented!()
    }
    fn work_details(&self, _: &str, _: &[String]) -> Result<Vec<WorkDetail>, DomainError> {
        unimplemented!()
    }
    fn tags_edit(
        &self,
        _: &str,
        _: &[String],
        _: &[String],
        _: &[i64],
        _: i64,
    ) -> Result<TagEditResult, DomainError> {
        unimplemented!()
    }
    fn tag_rename(
        &self,
        _: &str,
        _: i64,
        _: &str,
        _: bool,
        _: i64,
    ) -> Result<TagRenameResult, DomainError> {
        unimplemented!()
    }
    fn tag_delete(&self, _: &str, _: i64, _: i64) -> Result<TagDeleteResult, DomainError> {
        unimplemented!()
    }
    fn set_manual_code(
        &self,
        _: &str,
        folder: &str,
        code: Option<&str>,
        _: i64,
    ) -> Result<(), DomainError> {
        self.manual_codes
            .lock()
            .unwrap()
            .push((folder.to_owned(), code.map(str::to_owned)));
        Ok(())
    }
    fn sync_now(&self, _: &str) -> Result<SyncStats, DomainError> {
        unimplemented!()
    }
    fn upsert_write_op(&self, _: &str, _: &WriteOp) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn get_write_op(&self, _: &str, _: &str) -> Result<Option<WriteOp>, DomainError> {
        unimplemented!()
    }
    fn list_incomplete(&self, _: &str) -> Result<Vec<WriteOp>, DomainError> {
        unimplemented!()
    }
    fn delete_write_op(&self, _: &str, _: &str) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn get_dmm_prefix(&self, _: &str) -> Result<Option<String>, DomainError> {
        unimplemented!()
    }
    fn put_dmm_prefix(&self, _: &str, _: &str, _: i64) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn list_removed_values(&self, _: &str, _: &str) -> Result<Vec<(String, String)>, DomainError> {
        unimplemented!()
    }
    fn add_removed_value(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
        _: i64,
    ) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn remove_removed_value(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn find_actor_avatar(&self, _: &str, _: &str) -> Result<Option<String>, DomainError> {
        unimplemented!()
    }
    fn set_actor_avatar(&self, _: &str, _: &str, _: &str) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn write_target(&self, _: &str, _: &str) -> Result<(String, Option<String>), DomainError> {
        unimplemented!()
    }
    fn work_metadata(&self, _: &str, _: &str) -> Result<NfoMetadata, DomainError> {
        unimplemented!()
    }
    fn cover_hints(&self, _: &str, _: &str) -> Result<CoverHints, DomainError> {
        unimplemented!()
    }
    fn work_code_kind(&self, _: &str, _: &str) -> Result<Option<String>, DomainError> {
        unimplemented!()
    }
    fn commit_work_metadata(&self, _: &str, _: &WriteOp) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn update_nfo_import(
        &self,
        account: &str,
        item: &NfoItem,
        metadata: Option<&NfoMetadata>,
    ) -> Result<(), DomainError> {
        if let Some(gate) = self.gate.lock().unwrap().take() {
            let _ = gate.entered.send(());
            let _ = gate.release.recv_timeout(Duration::from_secs(10));
        }
        self.rows
            .lock()
            .unwrap()
            .entry(account.to_owned())
            .or_default()
            .push((
                item.folder_id.clone(),
                metadata.map(|metadata| metadata.title.clone()),
            ));
        Ok(())
    }
    fn pending_nfos(&self, _: &str) -> Result<Vec<NfoItem>, DomainError> {
        Ok(self.pending.lock().unwrap().clone())
    }
    fn main_video(&self, _: &str, _: &str) -> Result<Option<MainVideo>, DomainError> {
        unimplemented!()
    }
    fn subtitle_enqueue(&self, _: &str, _: &str, _: i64) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn subtitle_reset_running(&self, _: &str) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn subtitle_claim_next(&self, _: &str) -> Result<Option<SubtitleJob>, DomainError> {
        unimplemented!()
    }
    fn subtitle_set(
        &self,
        _: &str,
        _: &str,
        _: &SubtitleJobUpdate<'_>,
        _: i64,
    ) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn subtitle_fail_quota(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: i64,
    ) -> Result<Vec<SubtitleJob>, DomainError> {
        unimplemented!()
    }
    fn subtitle_jobs(&self, _: &str, _: &[String]) -> Result<Vec<SubtitleJob>, DomainError> {
        unimplemented!()
    }
    fn missing_photo_actors(
        &self,
        _: &str,
        _: i64,
        _: u32,
    ) -> Result<Vec<mypikpak_core::library::ports::MissingPhotoActor>, DomainError> {
        unimplemented!()
    }
    fn missing_photo_count(&self, _: &str, _: i64) -> Result<u64, DomainError> {
        unimplemented!()
    }
    fn photo_work_codes(
        &self,
        _: &str,
        _: &[i64],
    ) -> Result<Vec<mypikpak_core::library::ports::PhotoWorkCode>, DomainError> {
        unimplemented!()
    }
    fn save_actor_photo(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: i64,
        _: u64,
        _: Option<&[u8]>,
    ) -> Result<(), DomainError> {
        unimplemented!()
    }
    fn actor_photo(&self, _: &str, _: &str) -> Result<Option<Vec<u8>>, DomainError> {
        unimplemented!()
    }
    fn actor_photos(
        &self,
        _: &str,
        _: &[i64],
    ) -> Result<Vec<mypikpak_core::library::ports::ActorPhotoRow>, DomainError> {
        unimplemented!()
    }
    fn actor_photo_refs(
        &self,
        _: &str,
        _: &[i64],
    ) -> Result<Vec<mypikpak_core::library::ports::ActorPhotoRef>, DomainError> {
        unimplemented!()
    }
    fn prune_actor_photos(&self, _: &str) -> Result<(), DomainError> {
        unimplemented!()
    }
}

struct FixedReader;

impl NfoContentReader for FixedReader {
    fn read<'a>(&'a self, _: &'a str, _: &'a str) -> LibraryFuture<'a, TextBytes> {
        Box::pin(async {
            Ok(TextBytes {
                bytes: b"<movie><title>late-write</title></movie>".to_vec(),
                truncated: false,
            })
        })
    }
}

fn item() -> NfoItem {
    NfoItem {
        folder_id: "late".to_owned(),
        entry_id: "n".to_owned(),
        modified_at: Some(1),
        size: None,
    }
}

#[tokio::test]
async fn qr_w2_store_call_runs_outside_the_session_lock() {
    let fixture = Fixture::default();
    let session = fixture.build("library-w2-lock");
    let session_id = login(&fixture, &session, "synthetic-a").await;
    let store = Arc::new(FakeLibraryStore::default());
    store.pending.lock().unwrap().push(item());
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    *store.gate.lock().unwrap() = Some(WriteGate {
        entered: entered_tx,
        release: release_rx,
    });
    let service = Arc::new(LibraryService::new(
        session.clone(),
        Arc::clone(&store) as Arc<dyn LibraryStore>,
    ));
    let import = {
        let service = Arc::clone(&service);
        let session_id = session_id.clone();
        tokio::spawn(async move { service.nfo_import(&session_id, &FixedReader).await })
    };
    let helper = {
        let session = Arc::clone(&session);
        let session_id = session_id.clone();
        std::thread::spawn(move || -> bool {
            if entered_rx.recv_timeout(Duration::from_secs(5)).is_err() {
                let _ = release_tx.send(());
                return false;
            }
            let (probe_tx, probe_rx) = mpsc::channel();
            let probe_session = Arc::clone(&session);
            let probe_id = session_id.clone();
            let probe = std::thread::spawn(move || {
                let _ = probe_tx.send(probe_session.committed_account(&probe_id).is_ok());
            });
            let observed = probe_rx
                .recv_timeout(Duration::from_secs(1))
                .unwrap_or(false);
            let _ = release_tx.send(());
            let _ = probe.join();
            observed
        })
    };
    let observed = tokio::task::spawn_blocking(move || helper.join().expect("helper thread"))
        .await
        .expect("join helper");
    let imported = tokio::time::timeout(Duration::from_secs(5), import)
        .await
        .expect("import finishes after release")
        .expect("import task");
    assert!(
        observed,
        "reading the session state must not wait while the store call is gated"
    );
    assert_eq!(imported, Ok(1));
}

#[tokio::test]
async fn qr_w2_session_change_during_write_returns_session_changed() {
    let fixture = Fixture::default();
    let session = fixture.build("library-w2-change");
    let session_id = login(&fixture, &session, "synthetic-a").await;
    let store = Arc::new(FakeLibraryStore::default());
    store.pending.lock().unwrap().push(item());
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    *store.gate.lock().unwrap() = Some(WriteGate {
        entered: entered_tx,
        release: release_rx,
    });
    let service = Arc::new(LibraryService::new(
        session.clone(),
        Arc::clone(&store) as Arc<dyn LibraryStore>,
    ));
    let import = {
        let service = Arc::clone(&service);
        let session_id = session_id.clone();
        tokio::spawn(async move { service.nfo_import(&session_id, &FixedReader).await })
    };
    let (go_tx, go_rx) = tokio::sync::oneshot::channel::<()>();
    let (logged_out_tx, logged_out_rx) = mpsc::channel::<()>();
    let logout_task = {
        let session = Arc::clone(&session);
        let session_id = session_id.clone();
        tokio::spawn(async move {
            if go_rx.await.is_ok() {
                let _ = session.logout(logout_session(&session_id)).await;
                let _ = logged_out_tx.send(());
            }
        })
    };
    let helper = std::thread::spawn(move || -> bool {
        if entered_rx.recv_timeout(Duration::from_secs(5)).is_err() {
            let _ = release_tx.send(());
            return false;
        }
        let _ = go_tx.send(());
        let done = logged_out_rx.recv_timeout(Duration::from_secs(1)).is_ok();
        let _ = release_tx.send(());
        done
    });
    let logged_out = tokio::task::spawn_blocking(move || helper.join().expect("helper thread"))
        .await
        .expect("join helper");
    let imported = tokio::time::timeout(Duration::from_secs(5), import)
        .await
        .expect("import finishes after release")
        .expect("import task");
    let _ = logout_task.await;
    assert!(
        logged_out,
        "logout must proceed while the store write is on the blocking pool"
    );
    assert_eq!(imported, Err(DomainError::SessionChanged));
}

#[tokio::test]
async fn qr_w2_logout_keeps_library_rows_and_a_late_write_stays_in_its_account() {
    let fixture = Fixture::default();
    let session = fixture.build("library-w2-logout");
    let session_a = login(&fixture, &session, "account-a").await;
    let store = Arc::new(FakeLibraryStore::default());
    store.seed_row("account-a", "existing", "kept");
    store.pending.lock().unwrap().push(item());
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    *store.gate.lock().unwrap() = Some(WriteGate {
        entered: entered_tx,
        release: release_rx,
    });
    let service = Arc::new(LibraryService::new(
        session.clone(),
        Arc::clone(&store) as Arc<dyn LibraryStore>,
    ));
    let import = {
        let service = Arc::clone(&service);
        let session_a = session_a.clone();
        tokio::spawn(async move { service.nfo_import(&session_a, &FixedReader).await })
    };
    let release = Arc::new(std::sync::Mutex::new(Some(release_tx)));
    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
    let (released_tx, released_rx) = mpsc::channel::<()>();
    let helper = {
        let release = Arc::clone(&release);
        std::thread::spawn(move || -> bool {
            if entered_rx.recv_timeout(Duration::from_secs(5)).is_err() {
                if let Some(tx) = release.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                return true;
            }
            let _ = started_tx.send(());
            let forced = released_rx.recv_timeout(Duration::from_secs(3)).is_err();
            if forced && let Some(tx) = release.lock().unwrap().take() {
                let _ = tx.send(());
            }
            forced
        })
    };
    tokio::time::timeout(Duration::from_secs(5), started_rx)
        .await
        .expect("the store write must start")
        .expect("gate sender");
    let logout_result = tokio::time::timeout(
        Duration::from_secs(5),
        session.logout(logout_session(&session_a)),
    )
    .await;
    if logout_result.is_err() {
        if let Some(tx) = release.lock().unwrap().take() {
            let _ = tx.send(());
        }
        let _ = released_tx.send(());
        panic!("logout must not wait behind the store write");
    }
    logout_result.unwrap().unwrap();
    assert_eq!(
        store.rows_for("account-a"),
        vec![("existing".to_owned(), Some("kept".to_owned()))],
        "logout keeps the account's library rows"
    );

    let session_b = login(&fixture, &session, "account-b").await;
    assert_eq!(session.committed_account(&session_b).unwrap(), "account-b");
    if let Some(tx) = release.lock().unwrap().take() {
        let _ = tx.send(());
    }
    let _ = released_tx.send(());
    let imported = tokio::time::timeout(Duration::from_secs(5), import)
        .await
        .expect("import finishes after release")
        .expect("import task");
    let forced = tokio::task::spawn_blocking(move || helper.join().expect("helper thread"))
        .await
        .expect("join helper");
    assert!(
        !forced,
        "logout and login must not wait behind the store write"
    );
    assert_eq!(imported, Err(DomainError::SessionChanged));
    let mut rows_a = store.rows_for("account-a");
    rows_a.sort();
    assert_eq!(
        rows_a,
        vec![
            ("existing".to_owned(), Some("kept".to_owned())),
            ("late".to_owned(), Some("late-write".to_owned())),
        ],
        "the late write stays in the account captured before the session change"
    );
    assert!(
        store.rows_for("account-b").is_empty(),
        "the late write must not land in the new account"
    );
}

#[tokio::test]
async fn lc40_set_manual_code_validates_and_trims() {
    let fixture = Fixture::default();
    let session = fixture.build("library-lc40");
    let session_id = login(&fixture, &session, "synthetic-a").await;
    let store = Arc::new(FakeLibraryStore::default());
    let service = LibraryService::new(session.clone(), Arc::clone(&store) as Arc<dyn LibraryStore>);

    let long_ok = "A".repeat(40);
    let accepted: Vec<(&str, Option<&str>)> = vec![
        ("ABP-123", Some("ABP-123")),
        ("  abp-123  ", Some("abp-123")),
        ("FC2-PPV-1234567", Some("FC2-PPV-1234567")),
        ("A1", Some("A1")),
        ("HEYZO-010120-001", Some("HEYZO-010120-001")),
        (long_ok.as_str(), Some(long_ok.as_str())),
        ("", None),
        ("   ", None),
    ];
    for (input, expected) in accepted {
        store.manual_codes.lock().unwrap().clear();
        service
            .set_manual_code(&session_id, "work-a", Some(input), 1)
            .unwrap_or_else(|error| panic!("{input:?} should be accepted: {error:?}"));
        assert_eq!(
            store.manual_codes.lock().unwrap().as_slice(),
            &[("work-a".to_owned(), expected.map(str::to_owned))],
            "{input:?}"
        );
    }

    store.manual_codes.lock().unwrap().clear();
    service
        .set_manual_code(&session_id, "work-a", None, 1)
        .unwrap();
    assert_eq!(
        store.manual_codes.lock().unwrap().as_slice(),
        &[("work-a".to_owned(), None)]
    );

    let long_bad = "A".repeat(41);
    let refused: Vec<&str> = vec![
        "???",
        "abc/def",
        r"abc\def",
        "ab\ncd",
        "ab\tcd",
        "あいう",
        "ＡＢＣ",
        "..",
        long_bad.as_str(),
    ];
    for input in refused {
        store.manual_codes.lock().unwrap().clear();
        assert_eq!(
            service
                .set_manual_code(&session_id, "work-a", Some(input), 1)
                .unwrap_err(),
            DomainError::InvalidInput,
            "{input:?} must be refused"
        );
        assert!(
            store.manual_codes.lock().unwrap().is_empty(),
            "refused code {input:?} reached the store"
        );
    }
}

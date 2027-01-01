//! SAI-R6: `SubtitleUpload` implemented over the live drive listing and the
//! library upload facade (`LibraryService::put_file` / `LibraryService::outcome`).

use std::{collections::HashSet, sync::Arc};

use mypikpak_core::{
    drive::DriveService,
    library::{
        LibraryService,
        ports::{CloudWritePort, StagingPort},
    },
    playback::{PinFuture, subtitle_ai::ports::SubtitleUpload},
    search::fold_name,
    session::SessionService,
};
use mypikpak_domain::{drive::EntryId, error::DomainError};

use crate::wiring::library::whole_folder;

/// Desktop adapter for `SubtitleUpload`. Always reads folder contents live
/// from the server and delegates uploads/outcomes to `LibraryService`.
pub struct LibrarySubtitleUpload {
    session: Arc<SessionService>,
    drive: Arc<DriveService>,
    library: Arc<LibraryService>,
    staging: Arc<dyn StagingPort>,
    cloud: Arc<dyn CloudWritePort>,
}

impl LibrarySubtitleUpload {
    pub fn new(
        session: Arc<SessionService>,
        drive: Arc<DriveService>,
        library: Arc<LibraryService>,
        staging: Arc<dyn StagingPort>,
        cloud: Arc<dyn CloudWritePort>,
    ) -> Self {
        Self {
            session,
            drive,
            library,
            staging,
            cloud,
        }
    }

    async fn active_session(&self, account: &str) -> Result<String, DomainError> {
        let projection = self.session.restore_or_get_session().await?;
        let active = projection.session.ok_or(DomainError::StaleSession)?;
        if active.account_scope != account {
            return Err(DomainError::StaleSession);
        }
        Ok(active.session_id)
    }
}

impl SubtitleUpload for LibrarySubtitleUpload {
    fn taken_names<'a>(
        &'a self,
        account: &'a str,
        parent: Option<&'a EntryId>,
        names: &'a [String],
    ) -> PinFuture<'a, Result<Vec<String>, DomainError>> {
        Box::pin(async move {
            let session = self.active_session(account).await?;
            let entries =
                whole_folder(&self.drive, &session, parent.map(|id| id.0.as_str())).await?;
            let present: HashSet<String> = entries
                .into_iter()
                .map(|entry| fold_name(&entry.name))
                .collect();
            Ok(names
                .iter()
                .filter(|name| present.contains(&fold_name(name)))
                .cloned()
                .collect())
        })
    }

    fn put<'a>(
        &'a self,
        account: &'a str,
        parent: Option<&'a EntryId>,
        name: &'a str,
        bytes: Vec<u8>,
        request_id: &'a str,
    ) -> PinFuture<'a, Result<EntryId, DomainError>> {
        Box::pin(async move {
            let session = self.active_session(account).await?;
            self.library
                .put_file(
                    self.staging.as_ref(),
                    self.cloud.as_ref(),
                    account,
                    &session,
                    parent.map(|id| id.0.as_str()),
                    name,
                    bytes,
                    request_id,
                )
                .await
        })
    }

    fn outcome<'a>(
        &'a self,
        account: &'a str,
        request_id: &'a str,
    ) -> PinFuture<'a, Result<Option<EntryId>, DomainError>> {
        Box::pin(async move {
            self.library
                .outcome(self.cloud.as_ref(), account, request_id)
                .await
        })
    }
}

#[cfg(any(debug_assertions, feature = "dev-fake"))]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{platform::credentials::FakeCredentialStore, wiring::AppState};
    use mypikpak_core::{
        capability::{AdapterKind, CapabilityService},
        drive::{DriveFuture, DriveRemote, LIST_OPERATION},
        library::ports::{CloudEntry, LibraryFuture},
    };
    use mypikpak_domain::{
        drive::{
            DriveEntry, DriveEntryDetail, DriveListQuery, DrivePage, EntryCategory, EntryKind,
        },
        library::UploadOutcome,
        session::AccountScope,
        transfers::SourceGrantId,
    };
    #[cfg(any(debug_assertions, feature = "dev-fake"))]
    use mypikpak_provider_fake::auth::{Account, FakeAuth as SyntheticAuth};
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    fn drive_entry(id: &str, name: &str) -> DriveEntry {
        DriveEntry {
            width: None,
            height: None,
            id: EntryId(id.into()),
            name: name.into(),
            kind: EntryKind::File,
            category: EntryCategory::Other,
            size_bytes: None,
            content_hash: None,
            modified_at: None,
            created_at: None,
            starred: false,
        }
    }

    struct LiveOnlyDrive {
        pages: Mutex<Vec<Result<DrivePage, DomainError>>>,
        live_parents: Mutex<Vec<Option<String>>>,
        cached_calls: Mutex<usize>,
    }

    impl LiveOnlyDrive {
        fn new(pages: Vec<Result<DrivePage, DomainError>>) -> Arc<Self> {
            Arc::new(Self {
                pages: Mutex::new(pages),
                live_parents: Mutex::new(Vec::new()),
                cached_calls: Mutex::new(0),
            })
        }
    }

    impl DriveRemote for LiveOnlyDrive {
        fn list_directory<'a>(
            &'a self,
            _: &'a AccountScope,
            _: &'a DriveListQuery,
        ) -> DriveFuture<'a, DrivePage> {
            *self.cached_calls.lock().unwrap() += 1;
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }

        fn list_directory_live<'a>(
            &'a self,
            _: &'a AccountScope,
            query: &'a DriveListQuery,
        ) -> DriveFuture<'a, DrivePage> {
            self.live_parents
                .lock()
                .unwrap()
                .push(query.parent_id.as_ref().map(|id| id.0.clone()));
            let next = self.pages.lock().unwrap().remove(0);
            Box::pin(async move { next })
        }

        fn get_entry<'a>(
            &'a self,
            _: &'a AccountScope,
            _: &'a EntryId,
        ) -> DriveFuture<'a, DriveEntryDetail> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
    }

    fn unsupported<T: Send + 'static>() -> LibraryFuture<'static, T> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    #[derive(Default)]
    struct SpyUpload {
        staged: AtomicUsize,
        enqueued: AtomicUsize,
        by_id: Mutex<std::collections::HashMap<String, UploadOutcome>>,
        settled: Mutex<std::collections::HashMap<String, UploadOutcome>>,
        find_error: Mutex<Option<DomainError>>,
    }

    impl StagingPort for SpyUpload {
        fn stage<'a>(&'a self, _: &'a str, _: Vec<u8>) -> LibraryFuture<'a, String> {
            self.staged.fetch_add(1, Ordering::Relaxed);
            Box::pin(std::future::ready(Ok("sha1".into())))
        }

        fn grant<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: &'a str,
            _: &'a str,
        ) -> LibraryFuture<'a, SourceGrantId> {
            Box::pin(std::future::ready(Ok(SourceGrantId("g".into()))))
        }
    }

    impl CloudWritePort for SpyUpload {
        fn list<'a>(&'a self, _: &'a str, _: &'a str) -> LibraryFuture<'a, Vec<CloudEntry>> {
            unsupported()
        }

        fn create_folder<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: &'a str,
        ) -> LibraryFuture<'a, String> {
            unsupported()
        }

        fn move_video<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
            unsupported()
        }

        fn enqueue<'a>(
            &'a self,
            _: &'a str,
            _: Option<&'a str>,
            _: &'a str,
            _: SourceGrantId,
        ) -> LibraryFuture<'a, ()> {
            self.enqueued.fetch_add(1, Ordering::Relaxed);
            Box::pin(std::future::ready(Ok(())))
        }

        fn upload_outcome<'a>(
            &'a self,
            _: &'a str,
            request: &'a str,
        ) -> LibraryFuture<'a, UploadOutcome> {
            let outcome = self
                .settled
                .lock()
                .unwrap()
                .get(request)
                .cloned()
                .unwrap_or(UploadOutcome::Pending);
            Box::pin(std::future::ready(Ok(outcome)))
        }

        fn find_upload<'a>(
            &'a self,
            _: &'a str,
            request: &'a str,
        ) -> LibraryFuture<'a, Option<UploadOutcome>> {
            let result = match *self.find_error.lock().unwrap() {
                Some(err) => Err(err),
                None => Ok(self.by_id.lock().unwrap().get(request).cloned()),
            };
            Box::pin(std::future::ready(result))
        }

        fn trash<'a>(&'a self, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
            unsupported()
        }

        fn rename<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
            unsupported()
        }
    }

    async fn make_adapter(
        drive_remote: Arc<LiveOnlyDrive>,
        spy: Arc<SpyUpload>,
    ) -> (LibrarySubtitleUpload, String, tempfile::TempDir) {
        let credentials = FakeCredentialStore::new(Some(Account::A.credential()));
        let auth = Arc::new(SyntheticAuth::default());
        let state = AppState::with_session(
            "sai-upload-test".into(),
            Some(auth),
            Arc::new(credentials),
            true,
        )
        .unwrap();
        let snapshot = state.session.restore_or_get_session().await.unwrap();
        let account = snapshot.session.unwrap().account_scope;
        let catalog = include_str!("../../../../../specs/providers/pikpak/catalog.json");
        let capability = Arc::new(
            CapabilityService::new(catalog, &[(LIST_OPERATION, AdapterKind::Fake)]).unwrap(),
        );
        let drive = Arc::new(DriveService::new(
            capability,
            state.session.clone(),
            Some(drive_remote as Arc<dyn DriveRemote>),
        ));
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(
            mypikpak_storage_sqlite::SqliteTransferStore::open(&dir.path().join("lib.sqlite"))
                .unwrap(),
        );
        let library = Arc::new(LibraryService::new(state.session.clone(), store));
        let adapter = LibrarySubtitleUpload::new(
            state.session.clone(),
            drive,
            library,
            spy.clone() as Arc<dyn StagingPort>,
            spy as Arc<dyn CloudWritePort>,
        );
        (adapter, account, dir)
    }

    #[tokio::test]
    async fn sai_r6_the_taken_names_are_read_live() {
        let remote = LiveOnlyDrive::new(vec![
            Ok(DrivePage {
                items: vec![drive_entry("1", "MOVIE.ZH.SRT")],
                next_cursor: Some("page-2".into()),
            }),
            Ok(DrivePage {
                items: vec![drive_entry("2", "movie.zh.2.srt")],
                next_cursor: None,
            }),
        ]);
        let spy = Arc::new(SpyUpload::default());
        let (adapter, account, _dir) = make_adapter(remote.clone(), spy).await;
        let candidates = vec![
            "movie.zh.srt".into(),
            "Movie.zh.2.srt".into(),
            "movie.zh.3.srt".into(),
        ];
        // Root folder (`parent = None`) walks both live pages and folds names.
        let taken = adapter
            .taken_names(&account, None, &candidates)
            .await
            .unwrap();
        assert_eq!(taken, vec!["movie.zh.srt", "Movie.zh.2.srt"]);
        assert_eq!(*remote.cached_calls.lock().unwrap(), 0);
        assert_eq!(*remote.live_parents.lock().unwrap(), vec![None, None]);
    }

    #[tokio::test]
    async fn sai_r6_a_failed_listing_uploads_nothing() {
        let remote = LiveOnlyDrive::new(vec![
            Ok(DrivePage {
                items: vec![drive_entry("1", "movie.zh.srt")],
                next_cursor: Some("page-2".into()),
            }),
            Err(DomainError::NetworkFailed),
        ]);
        let spy = Arc::new(SpyUpload::default());
        let (adapter, account, _dir) = make_adapter(remote.clone(), spy.clone()).await;
        let parent = EntryId("folder-1".into());
        let candidates = vec!["movie.zh.srt".into(), "movie.zh.2.srt".into()];

        let result = adapter
            .taken_names(&account, Some(&parent), &candidates)
            .await;
        assert_eq!(result, Err(DomainError::NetworkFailed));
        if let Ok(taken) = result
            && let Some(free) = candidates.iter().find(|name| !taken.contains(*name))
        {
            let _ = adapter
                .put(&account, Some(&parent), free, b"1\n".to_vec(), "req-1")
                .await;
        }
        assert_eq!(spy.staged.load(Ordering::Relaxed), 0);
        assert_eq!(spy.enqueued.load(Ordering::Relaxed), 0);
        assert_eq!(*remote.cached_calls.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn sai_r6_the_upload_answers_the_service_as_its_port_says() {
        let remote = LiveOnlyDrive::new(vec![]);
        let spy = Arc::new(SpyUpload::default());
        let (adapter, account, _dir) = make_adapter(remote, spy.clone()).await;

        // Unknown request id -> Ok(None).
        assert_eq!(adapter.outcome(&account, "run-1").await, Ok(None));

        // Failed and cancelled tries only -> Ok(None).
        spy.by_id
            .lock()
            .unwrap()
            .insert("run-1".into(), UploadOutcome::Failed { code: "ERR".into() });
        spy.by_id
            .lock()
            .unwrap()
            .insert("run-1.2".into(), UploadOutcome::Cancelled);
        assert_eq!(adapter.outcome(&account, "run-1").await, Ok(None));

        // A pending try that settles to Failed -> Ok(None).
        spy.by_id
            .lock()
            .unwrap()
            .insert("run-1.3".into(), UploadOutcome::Pending);
        spy.settled.lock().unwrap().insert(
            "run-1.3".into(),
            UploadOutcome::Failed { code: "ERR".into() },
        );
        assert_eq!(adapter.outcome(&account, "run-1").await, Ok(None));

        // A pending try that stays Pending -> Err(OutcomeUnknown).
        spy.settled.lock().unwrap().remove("run-1.3");
        assert_eq!(
            adapter.outcome(&account, "run-1").await,
            Err(DomainError::OutcomeUnknown)
        );

        // A completed try -> Ok(Some(EntryId)).
        spy.by_id.lock().unwrap().insert(
            "run-1.3".into(),
            UploadOutcome::Completed {
                entry_id: "entry-3".into(),
                final_name: "film.zh.srt".into(),
            },
        );
        assert_eq!(
            adapter.outcome(&account, "run-1").await,
            Ok(Some(EntryId("entry-3".into())))
        );

        // Storage error -> Err.
        *spy.find_error.lock().unwrap() = Some(DomainError::NetworkFailed);
        assert_eq!(
            adapter.outcome(&account, "run-1").await,
            Err(DomainError::NetworkFailed)
        );
    }
}

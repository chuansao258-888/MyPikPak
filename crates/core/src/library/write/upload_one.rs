//! SCRX R3: the shared upload primitive. `steps.rs` uploads a video/NFO under a
//! temporary name (then renames) via `enqueue_and_wait`; the subtitle worker
//! uploads a finished file directly via `upload_one`.

use super::super::ports::{CloudWritePort, StagingPort};
use crate::session::SessionService;
use mypikpak_domain::{error::DomainError, library::UploadOutcome};

/// Grant, enqueue and wait for settlement. `fence` runs between the grant and
/// the enqueue so a session switch is caught mid-upload (unchanged behaviour
/// for the write-op path).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn enqueue_and_wait(
    staging: &dyn StagingPort,
    cloud: &dyn CloudWritePort,
    account: &str,
    session: &str,
    folder_id: Option<&str>,
    formal_name: &str,
    temp_name: &str,
    sha1: &str,
    request: &str,
    fence: &(dyn Fn() -> Result<(), DomainError> + Sync),
) -> Result<UploadOutcome, DomainError> {
    fence()?;
    let grant = staging.grant(session, sha1, formal_name, temp_name).await?;
    fence()?;
    cloud.enqueue(session, folder_id, request, grant).await?;
    cloud.upload_outcome(account, request).await
}

/// SAI-R6: reject requests targeting an account other than the signed-in one.
pub(crate) fn require_account(session: &SessionService, account: &str) -> Result<(), DomainError> {
    if session.current_account().as_deref() == Some(account) {
        Ok(())
    } else {
        Err(DomainError::StaleSession)
    }
}

/// Map a settled upload outcome to its entry id, checking `expected_name` when set.
pub(crate) fn map_outcome(
    outcome: UploadOutcome,
    expected_name: Option<&str>,
) -> Result<String, DomainError> {
    match outcome {
        UploadOutcome::Completed {
            entry_id,
            final_name,
        } if expected_name.is_none_or(|name| final_name == name) => Ok(entry_id),
        // SPC-B01/B02: a quota refusal keeps its typed reason, so a subtitle
        // row can say why instead of the generic failure.
        UploadOutcome::Failed { code } => {
            Err(crate::transfers::quota_error(Some(&code)).unwrap_or(DomainError::FileFailed))
        }
        UploadOutcome::Cancelled => Err(DomainError::Cancelled),
        UploadOutcome::Pending => Err(DomainError::OutcomeUnknown),
        _ => Err(DomainError::RequestConflict),
    }
}

/// SCRX R3: stage `bytes` and upload them directly under the final name.
/// The staging file is deleted on every exit path.
pub(crate) async fn upload_one(
    staging: &dyn StagingPort,
    cloud: &dyn CloudWritePort,
    account: &str,
    session: &str,
    folder_id: &str,
    name: &str,
    bytes: Vec<u8>,
) -> Result<String, DomainError> {
    // Fresh id per attempt (the legacy tag was random per call).
    let request = format!(
        "{}{}",
        crate::library::LIBRARY_SUBTITLE_REQUEST_PREFIX,
        crate::shared::ids::new_id(&[])
    );
    upload_with_request(
        staging,
        cloud,
        account,
        session,
        Some(folder_id),
        name,
        bytes,
        &request,
    )
    .await
}

/// SAI-R6: build the request id for `attempt` (`1` -> `<base>`, `n` -> `<base>.<n>`).
/// Returns `None` when the resulting id is not ASCII or exceeds 64 bytes.
fn try_request_id(base: &str, attempt: u32) -> Option<String> {
    let id = if attempt == 1 {
        base.to_owned()
    } else {
        format!("{base}.{attempt}")
    };
    (id.is_ascii() && id.len() <= 64).then_some(id)
}

pub(crate) enum TryScan {
    /// A try completed, or a pending try was waited on and settled.
    Settled(UploadOutcome),
    /// First unused try id (`<= 64` ASCII bytes); no try is pending or complete.
    NextFree(String),
    /// All usable try ids are already failed or cancelled.
    Exhausted,
}

/// SAI-R6: scan tries `<base>`, `<base>.2`, … up to `SAI_UPLOAD_MAX_TRIES`.
/// Completed wins immediately; otherwise a pending try is waited for.
// reuse-ignore: shared try-id scanner backing LibraryService::outcome and upload_with_request
pub(crate) async fn scan_tries(
    cloud: &dyn CloudWritePort,
    account: &str,
    base: &str,
) -> Result<TryScan, DomainError> {
    if base.len() > 64 || !base.is_ascii() {
        return Err(DomainError::InvalidInput);
    }
    let mut pending_id: Option<String> = None;
    let mut first_free: Option<String> = None;
    for attempt in 1..=crate::limits::SAI_UPLOAD_MAX_TRIES {
        let Some(id) = try_request_id(base, attempt) else {
            break;
        };
        let Some(existing) = cloud.find_upload(account, &id).await? else {
            first_free.get_or_insert(id);
            continue;
        };
        match existing {
            UploadOutcome::Completed { .. } => return Ok(TryScan::Settled(existing)),
            UploadOutcome::Pending => {
                pending_id.get_or_insert(id);
            }
            UploadOutcome::Failed { .. } | UploadOutcome::Cancelled => {}
        }
    }
    if let Some(id) = pending_id {
        let settled = cloud.upload_outcome(account, &id).await?;
        return Ok(TryScan::Settled(settled));
    }
    Ok(match first_free {
        Some(id) => TryScan::NextFree(id),
        None => TryScan::Exhausted,
    })
}

/// Stage and upload a file using the caller's request id.
/// `folder_id` of `None` targets the root folder.
#[allow(clippy::too_many_arguments)]
// reuse-ignore: shared internal upload primitive backing LibraryService::put_file and upload_one
pub(crate) async fn upload_with_request(
    staging: &dyn StagingPort,
    cloud: &dyn CloudWritePort,
    account: &str,
    session: &str,
    folder_id: Option<&str>,
    name: &str,
    bytes: Vec<u8>,
    request: &str,
) -> Result<String, DomainError> {
    // SAI-R6: reuse a completed/pending try, otherwise use the first free try id.
    let attempt_id = match scan_tries(cloud, account, request).await? {
        TryScan::Settled(outcome) => return map_outcome(outcome, Some(name)),
        TryScan::NextFree(id) => id,
        TryScan::Exhausted => return Err(DomainError::RequestConflict),
    };
    let sha1 = staging.stage(name, bytes).await?.to_ascii_lowercase();
    let result = enqueue_and_wait(
        staging,
        cloud,
        account,
        session,
        folder_id,
        name,
        name,
        &sha1,
        &attempt_id,
        &|| Ok(()),
    )
    .await;
    let _ = staging.discard(&sha1).await;
    map_outcome(result?, Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        capability::{AdapterKind, CapabilityService},
        library::ports::{CloudEntry, LibraryFuture},
        session::{
            AuthRemote, LOGIN_OPERATION,
            test_support::{StubAuth, StubCredentialStore},
        },
    };
    use mypikpak_domain::transfers::SourceGrantId;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Fake {
        request: Mutex<String>,
        folder: Mutex<Option<Option<String>>>,
        final_name: Mutex<String>,
        staged: Mutex<usize>,
        enqueued: Mutex<usize>,
        find_calls: Mutex<usize>,
        existing: Mutex<Option<UploadOutcome>>,
    }

    impl StagingPort for Fake {
        fn stage<'a>(&'a self, _: &'a str, _: Vec<u8>) -> LibraryFuture<'a, String> {
            *self.staged.lock().unwrap() += 1;
            Box::pin(async { Ok("digest".into()) })
        }
        fn grant<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: &'a str,
            _: &'a str,
        ) -> LibraryFuture<'a, SourceGrantId> {
            Box::pin(async { Ok(SourceGrantId("grant".into())) })
        }
    }

    impl CloudWritePort for Fake {
        fn list<'a>(&'a self, _: &'a str, _: &'a str) -> LibraryFuture<'a, Vec<CloudEntry>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn create_folder<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: &'a str,
        ) -> LibraryFuture<'a, String> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn move_video<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn enqueue<'a>(
            &'a self,
            _: &'a str,
            folder: Option<&'a str>,
            request: &'a str,
            _: SourceGrantId,
        ) -> LibraryFuture<'a, ()> {
            *self.request.lock().unwrap() = request.into();
            *self.folder.lock().unwrap() = Some(folder.map(str::to_owned));
            *self.enqueued.lock().unwrap() += 1;
            Box::pin(async { Ok(()) })
        }
        fn upload_outcome<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
        ) -> LibraryFuture<'a, UploadOutcome> {
            let final_name = self.final_name.lock().unwrap().clone();
            Box::pin(async move {
                Ok(UploadOutcome::Completed {
                    entry_id: "entry".into(),
                    final_name,
                })
            })
        }
        fn find_upload<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
        ) -> LibraryFuture<'a, Option<UploadOutcome>> {
            *self.find_calls.lock().unwrap() += 1;
            let outcome = self.existing.lock().unwrap().clone();
            Box::pin(async move { Ok(outcome) })
        }
        fn trash<'a>(&'a self, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn rename<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
    }

    async fn signed_in_session() -> (Arc<SessionService>, String) {
        let catalog = include_str!("../../../../../specs/providers/pikpak/catalog.json");
        let capability =
            CapabilityService::new(catalog, &[(LOGIN_OPERATION, AdapterKind::Fake)]).unwrap();
        let session = Arc::new(SessionService::new(
            "sai-r6-test".into(),
            Arc::new(capability),
            Some(Arc::new(StubAuth::synthetic()) as Arc<dyn AuthRemote>),
            Arc::new(StubCredentialStore::default()),
        ));
        let started = session.start_login().await.unwrap();
        session.run_login(&started.attempt_id).await;
        let account = session.current_account().unwrap();
        (session, account)
    }

    #[tokio::test]
    async fn sai_r6_an_upload_keeps_the_request_id_it_was_given() {
        let fake = Fake::default();
        *fake.final_name.lock().unwrap() = "film.zh.srt".into();
        let result = upload_with_request(
            &fake,
            &fake,
            "account",
            "session",
            Some("folder"),
            "film.zh.srt",
            vec![1],
            "run-id",
        )
        .await;
        assert_eq!(result.unwrap(), "entry");
        assert_eq!(*fake.request.lock().unwrap(), "run-id");
    }

    #[tokio::test]
    async fn sai_r6_the_same_request_id_makes_no_second_file() {
        let fake = Fake::default();
        *fake.existing.lock().unwrap() = Some(UploadOutcome::Pending);
        *fake.final_name.lock().unwrap() = "film.zh.srt".into();
        let result = upload_with_request(
            &fake,
            &fake,
            "account",
            "session",
            Some("folder"),
            "film.zh.srt",
            vec![1],
            "run-id",
        )
        .await;
        assert_eq!(result.unwrap(), "entry");
        assert_eq!(*fake.staged.lock().unwrap(), 0);
        assert_eq!(*fake.enqueued.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn sai_r6_a_file_goes_to_the_root_folder() {
        let fake = Fake::default();
        *fake.final_name.lock().unwrap() = "film.zh.srt".into();
        let result = upload_with_request(
            &fake,
            &fake,
            "account",
            "session",
            None,
            "film.zh.srt",
            vec![1],
            "root-run-id",
        )
        .await;
        assert_eq!(result.unwrap(), "entry");
        assert_eq!(*fake.folder.lock().unwrap(), Some(None));
        assert_eq!(*fake.request.lock().unwrap(), "root-run-id");
    }

    #[tokio::test]
    async fn sai_r6_another_account_uploads_nothing() {
        let (session, active_account) = signed_in_session().await;
        assert_ne!(active_account, "other-account");
        assert_eq!(
            require_account(&session, "other-account"),
            Err(DomainError::StaleSession)
        );
        assert_eq!(require_account(&session, &active_account), Ok(()));
        let fake = Fake::default();
        let put = match require_account(&session, "other-account") {
            Ok(()) => {
                upload_with_request(
                    &fake,
                    &fake,
                    "other-account",
                    "session",
                    None,
                    "film.zh.srt",
                    vec![1],
                    "run-id",
                )
                .await
            }
            Err(err) => Err(err),
        };
        assert_eq!(put, Err(DomainError::StaleSession));
        assert_eq!(*fake.staged.lock().unwrap(), 0);
        assert_eq!(*fake.enqueued.lock().unwrap(), 0);
        assert_eq!(*fake.find_calls.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn sai_r6_a_changed_final_name_is_a_conflict() {
        let fake = Fake::default();
        *fake.final_name.lock().unwrap() = "film.zh (1).srt".into();
        let result = upload_with_request(
            &fake,
            &fake,
            "account",
            "session",
            Some("folder"),
            "film.zh.srt",
            vec![1],
            "run-id",
        )
        .await;
        assert_eq!(result, Err(DomainError::RequestConflict));
    }

    #[derive(Default)]
    struct QueueFake {
        by_id: Mutex<std::collections::HashMap<String, UploadOutcome>>,
        settled: Mutex<std::collections::HashMap<String, UploadOutcome>>,
        enqueued: Mutex<Vec<String>>,
        staged: Mutex<usize>,
        waited: Mutex<Vec<String>>,
        find_error: Mutex<Option<DomainError>>,
    }

    impl StagingPort for QueueFake {
        fn stage<'a>(&'a self, _: &'a str, _: Vec<u8>) -> LibraryFuture<'a, String> {
            *self.staged.lock().unwrap() += 1;
            Box::pin(async { Ok("digest".into()) })
        }
        fn grant<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: &'a str,
            _: &'a str,
        ) -> LibraryFuture<'a, SourceGrantId> {
            Box::pin(async { Ok(SourceGrantId("grant".into())) })
        }
    }

    impl CloudWritePort for QueueFake {
        fn list<'a>(&'a self, _: &'a str, _: &'a str) -> LibraryFuture<'a, Vec<CloudEntry>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn create_folder<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: &'a str,
        ) -> LibraryFuture<'a, String> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn move_video<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn enqueue<'a>(
            &'a self,
            _: &'a str,
            _: Option<&'a str>,
            request: &'a str,
            _: SourceGrantId,
        ) -> LibraryFuture<'a, ()> {
            self.enqueued.lock().unwrap().push(request.to_owned());
            Box::pin(async { Ok(()) })
        }
        fn upload_outcome<'a>(
            &'a self,
            _: &'a str,
            request: &'a str,
        ) -> LibraryFuture<'a, UploadOutcome> {
            self.waited.lock().unwrap().push(request.to_owned());
            let outcome = self
                .settled
                .lock()
                .unwrap()
                .get(request)
                .cloned()
                .unwrap_or(UploadOutcome::Completed {
                    entry_id: format!("entry-{request}"),
                    final_name: "film.zh.srt".into(),
                });
            Box::pin(async move { Ok(outcome) })
        }
        fn find_upload<'a>(
            &'a self,
            _: &'a str,
            request: &'a str,
        ) -> LibraryFuture<'a, Option<UploadOutcome>> {
            if let Some(err) = *self.find_error.lock().unwrap() {
                return Box::pin(async move { Err(err) });
            }
            let outcome = self.by_id.lock().unwrap().get(request).cloned();
            Box::pin(async move { Ok(outcome) })
        }
        fn trash<'a>(&'a self, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn rename<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> LibraryFuture<'a, ()> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
    }

    #[tokio::test]
    async fn sai_r6_a_failed_upload_can_be_tried_again() {
        let queue = QueueFake::default();
        queue
            .by_id
            .lock()
            .unwrap()
            .insert("run".into(), UploadOutcome::Failed { code: "ERR".into() });
        // Failed try 1 -> scan sees next free try `run.2`.
        assert!(matches!(
            scan_tries(&queue, "acct", "run").await.unwrap(),
            TryScan::NextFree(ref id) if id == "run.2"
        ));
        let entry = upload_with_request(
            &queue,
            &queue,
            "acct",
            "sess",
            None,
            "film.zh.srt",
            vec![1],
            "run",
        )
        .await
        .unwrap();
        assert_eq!(entry, "entry-run.2");
        assert_eq!(*queue.enqueued.lock().unwrap(), vec!["run.2"]);

        // Cancelled try 2 -> next retry uses `run.3`.
        queue
            .by_id
            .lock()
            .unwrap()
            .insert("run.2".into(), UploadOutcome::Cancelled);
        let entry = upload_with_request(
            &queue,
            &queue,
            "acct",
            "sess",
            None,
            "film.zh.srt",
            vec![1],
            "run",
        )
        .await
        .unwrap();
        assert_eq!(entry, "entry-run.3");
        assert_eq!(*queue.enqueued.lock().unwrap(), vec!["run.2", "run.3"]);

        // Exhausting all 20 tries returns RequestConflict.
        for n in 1..=crate::limits::SAI_UPLOAD_MAX_TRIES {
            let id = try_request_id("full", n).unwrap();
            queue
                .by_id
                .lock()
                .unwrap()
                .insert(id, UploadOutcome::Failed { code: "ERR".into() });
        }
        assert!(matches!(
            scan_tries(&queue, "acct", "full").await.unwrap(),
            TryScan::Exhausted
        ));
        let err = upload_with_request(
            &queue,
            &queue,
            "acct",
            "sess",
            None,
            "film.zh.srt",
            vec![1],
            "full",
        )
        .await;
        assert_eq!(err, Err(DomainError::RequestConflict));

        // Base id of 63 bytes leaves no room for `.2` (65 bytes > 64).
        let long_base = "a".repeat(63);
        queue
            .by_id
            .lock()
            .unwrap()
            .insert(long_base.clone(), UploadOutcome::Cancelled);
        let err = upload_with_request(
            &queue,
            &queue,
            "acct",
            "sess",
            None,
            "film.zh.srt",
            vec![1],
            &long_base,
        )
        .await;
        assert_eq!(err, Err(DomainError::RequestConflict));

        // Storage errors propagate.
        *queue.find_error.lock().unwrap() = Some(DomainError::NetworkFailed);
        assert_eq!(
            scan_tries(&queue, "acct", "run").await.err(),
            Some(DomainError::NetworkFailed)
        );
    }

    #[tokio::test]
    async fn sai_r6_a_finished_try_is_found_and_not_sent_again() {
        // Try 1 failed, try 2 completed -> returns try 2 without staging or enqueueing.
        let queue = QueueFake::default();
        queue
            .by_id
            .lock()
            .unwrap()
            .insert("run".into(), UploadOutcome::Failed { code: "ERR".into() });
        queue.by_id.lock().unwrap().insert(
            "run.2".into(),
            UploadOutcome::Completed {
                entry_id: "done-2".into(),
                final_name: "film.zh.srt".into(),
            },
        );
        let entry = upload_with_request(
            &queue,
            &queue,
            "acct",
            "sess",
            None,
            "film.zh.srt",
            vec![1],
            "run",
        )
        .await
        .unwrap();
        assert_eq!(entry, "done-2");
        assert_eq!(*queue.staged.lock().unwrap(), 0);
        assert!(queue.enqueued.lock().unwrap().is_empty());

        // Try 1 failed, try 2 pending -> waits for try 2 and never enqueues try 3.
        let pending = QueueFake::default();
        pending
            .by_id
            .lock()
            .unwrap()
            .insert("run".into(), UploadOutcome::Failed { code: "ERR".into() });
        pending
            .by_id
            .lock()
            .unwrap()
            .insert("run.2".into(), UploadOutcome::Pending);
        pending.settled.lock().unwrap().insert(
            "run.2".into(),
            UploadOutcome::Completed {
                entry_id: "waited-2".into(),
                final_name: "film.zh.srt".into(),
            },
        );
        let entry = upload_with_request(
            &pending,
            &pending,
            "acct",
            "sess",
            None,
            "film.zh.srt",
            vec![1],
            "run",
        )
        .await
        .unwrap();
        assert_eq!(entry, "waited-2");
        assert_eq!(*pending.waited.lock().unwrap(), vec!["run.2"]);
        assert_eq!(*pending.staged.lock().unwrap(), 0);
        assert!(pending.enqueued.lock().unwrap().is_empty());
    }
}

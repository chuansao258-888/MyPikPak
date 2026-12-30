//! SCRX R3: the shared upload primitive. `steps.rs` uploads a video/NFO under a
//! temporary name (then renames) via `enqueue_and_wait`; the subtitle worker
//! uploads a finished file directly via `upload_one`.

use super::super::ports::{CloudWritePort, StagingPort};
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
    folder_id: &str,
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
    let sha1 = staging.stage(name, bytes).await?.to_ascii_lowercase();
    // Fresh id per attempt (the legacy tag was random per call).
    let request = format!(
        "{}{}",
        crate::library::LIBRARY_SUBTITLE_REQUEST_PREFIX,
        crate::shared::ids::new_id(&[])
    );
    if request.len() > 64 || !request.is_ascii() {
        let _ = staging.discard(&sha1).await;
        return Err(DomainError::InvalidInput);
    }
    let result = enqueue_and_wait(
        staging,
        cloud,
        account,
        session,
        folder_id,
        name,
        name,
        &sha1,
        &request,
        &|| Ok(()),
    )
    .await;
    let _ = staging.discard(&sha1).await;
    match result? {
        UploadOutcome::Completed {
            entry_id,
            final_name,
        } if final_name == name => Ok(entry_id),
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

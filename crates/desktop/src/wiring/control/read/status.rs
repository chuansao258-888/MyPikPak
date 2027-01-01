//! `status` command: reads the stored state of the index without starting a build (CLI-R16).

use mypikpak_domain::control::{ControlData, ControlOutcome};

use super::super::errors::to_control_error;
use super::ReadContext;

// reuse-ignore: reads stored index status without starting a build; quota::run reads account quota
pub async fn run(ctx: &dyn ReadContext, session_id: Option<&str>) -> (ControlOutcome, u64) {
    match ctx.index_status(session_id).await {
        Ok(snapshot) => (
            ControlOutcome::Data(ControlData::Status {
                index: snapshot.index,
                indexed_entries: snapshot.indexed_entries,
            }),
            0,
        ),
        Err(error) => (ControlOutcome::Error(to_control_error(error)), 0),
    }
}

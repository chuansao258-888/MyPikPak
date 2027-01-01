//! `quota` command: returns space and transfer quota as shown on the account page.

use mypikpak_domain::control::{ControlData, ControlOutcome};

use super::super::errors::to_control_error;
use super::ReadContext;

// reuse-ignore: returns account quota as the page shows it; status::run reads index state
pub async fn run(ctx: &dyn ReadContext, session_id: &str) -> (ControlOutcome, u64) {
    match ctx.quota(session_id).await {
        Ok(quota) => (ControlOutcome::Data(ControlData::Quota(quota)), 0),
        Err(error) => (ControlOutcome::Error(to_control_error(error)), 0),
    }
}

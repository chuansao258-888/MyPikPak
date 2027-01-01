//! SAI-R7: the newest lines of a video, for the list of subtitles.

use super::super::{ports::AiSubtitleSource, srt};
use super::SubtitleAiService;
use crate::{
    playback::PinFuture,
    shared::{store_call::store_call, sync::lock},
};
use mypikpak_domain::{error::DomainError, playback::EntryId};
use std::sync::Arc;

impl SubtitleAiService {
    fn live_lines(&self, account: &str, entry: &EntryId) -> Option<String> {
        lock(&self.state).live_srt_of(account, entry)
    }
}

impl SubtitleAiService {
    /// The newest stored run of this video, for the page after a restart.
    pub async fn stored_of_entry(
        &self,
        expected_session_id: &str,
        entry: &EntryId,
    ) -> Result<Option<super::super::RunSnapshot>, DomainError> {
        let account = self.deps.session.committed_account(expected_session_id)?;
        let runs = Arc::clone(&self.deps.runs);
        let owned = entry.clone();
        let mut stored = store_call(move || runs.load_runs_of_entry(&account, &owned)).await?;
        stored.sort_by_key(|run| std::cmp::Reverse(run.updated_at_ms));
        let snapshots: Vec<_> = stored.iter().map(|run| run.snapshot()).collect();
        Ok(super::choose_run_of_entry(&snapshots, entry))
    }
}

impl AiSubtitleSource for SubtitleAiService {
    fn newest_lines<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<Option<String>, DomainError>> {
        Box::pin(async move {
            if let Some(text) = self.live_lines(account, entry) {
                return Ok(Some(text));
            }
            let runs = Arc::clone(&self.deps.runs);
            let account = account.to_owned();
            let entry = entry.clone();
            let stored = store_call(move || runs.load_runs_of_entry(&account, &entry)).await?;
            Ok(stored
                .into_iter()
                .filter(|run| !run.lines.is_empty())
                .max_by_key(|run| run.updated_at_ms)
                .and_then(|run| srt::write(&run.lines)))
        })
    }
}

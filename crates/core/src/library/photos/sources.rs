//! APH-R7: which sources of one photo run can still be asked.

use mypikpak_domain::{error::DomainError, limits::ACTOR_PHOTO_MAX_FAILURES};

/// Each source has its own failure counter. The two picture hosts are two
/// sources: a picture of DMM says nothing about the host of JavDB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    JavDbPages,
    Dmm,
    JavDbPictures,
    DmmPictures,
}

impl Source {
    const COUNT: usize = Self::DmmPictures as usize + 1;
}

fn network_failure(error: DomainError) -> bool {
    matches!(
        error,
        DomainError::NetworkFailed
            | DomainError::DriveTimeout
            | DomainError::DriveInvalidResponse
            | DomainError::RateLimited
            | DomainError::RateLimitedFor(_)
    )
}

#[derive(Debug, Default)]
pub(super) struct SourceState {
    failures: [u8; Source::COUNT],
    javdb_closed: bool,
}

impl SourceState {
    /// Only an answer of the source itself clears its failures.
    pub fn answered(&mut self, source: Source) {
        self.failures[source as usize] = 0;
        if source == Source::JavDbPages {
            self.javdb_closed = false;
        }
    }

    /// A refusal is neither an answer nor a network failure.
    pub fn failed(&mut self, source: Source, error: DomainError) {
        if network_failure(error) {
            let failures = &mut self.failures[source as usize];
            *failures = failures.saturating_add(1);
        }
    }

    /// APH-R6: the door is closed, JavDB was not asked or refused.
    pub fn javdb_door_closed(&mut self) {
        self.javdb_closed = true;
    }

    /// Three failures in a row.
    fn is_down(&self, source: Source) -> bool {
        self.failures[source as usize] >= ACTOR_PHOTO_MAX_FAILURES
    }

    /// Pages without pictures are of no use, so a dead host takes its site
    /// out: neither of the two is asked again in this run.
    pub fn javdb_down(&self) -> bool {
        self.is_down(Source::JavDbPages) || self.is_down(Source::JavDbPictures)
    }

    pub fn picture_host_down(&self, host: Source) -> bool {
        self.is_down(host)
    }

    pub fn dmm_down(&self) -> bool {
        self.is_down(Source::Dmm) || self.is_down(Source::DmmPictures)
    }

    /// The run goes on without JavDB: closed door, or as good as closed.
    pub fn javdb_missing(&self) -> bool {
        self.javdb_closed || self.javdb_down()
    }

    /// Neither site is left. A network that blocks one of them still gets the
    /// pictures of the other.
    pub fn exhausted(&self) -> bool {
        self.javdb_missing() && self.dmm_down()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: DomainError = DomainError::NetworkFailed;

    fn fail(state: &mut SourceState, source: Source, times: u8) {
        for _ in 0..times {
            state.failed(source, DOWN);
        }
    }

    #[test]
    fn aph_r7_only_an_answer_of_the_same_source_clears_its_failures() {
        let mut state = SourceState::default();
        fail(&mut state, Source::Dmm, 2);
        state.answered(Source::JavDbPages);
        state.answered(Source::JavDbPictures);
        state.answered(Source::DmmPictures);
        state.javdb_door_closed();
        fail(&mut state, Source::Dmm, 1);
        assert!(state.is_down(Source::Dmm));

        let mut state = SourceState::default();
        fail(&mut state, Source::Dmm, 2);
        state.answered(Source::Dmm);
        fail(&mut state, Source::Dmm, 2);
        assert!(!state.is_down(Source::Dmm));
        state.failed(Source::Dmm, DomainError::ScrapeSourceUnavailable);
        assert!(!state.is_down(Source::Dmm), "a refusal does not count");
    }

    #[test]
    fn aph_r7_the_run_is_over_when_both_sites_are_out() {
        let three = |sources: &[Source], closed: bool| {
            let mut state = SourceState::default();
            for source in sources {
                fail(&mut state, *source, 3);
            }
            if closed {
                state.javdb_door_closed();
            }
            state.exhausted()
        };
        assert!(!three(&[], true));
        assert!(!three(&[Source::JavDbPages], false));
        assert!(!three(&[Source::Dmm], false));
        assert!(three(&[Source::Dmm], true));
        assert!(three(&[Source::JavDbPages, Source::Dmm], false));
        assert!(!three(&[Source::JavDbPictures], true));
        assert!(!three(&[Source::DmmPictures], false));
        assert!(three(&[Source::DmmPictures], true));
        assert!(three(&[Source::JavDbPictures, Source::Dmm], false));
        assert!(three(&[Source::JavDbPictures, Source::DmmPictures], false));
    }
}

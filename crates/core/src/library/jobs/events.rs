use mypikpak_domain::library::{ScrapeCandidate, ScrapeProgressEvent};

/// B8/B14: who started an open scrape preview job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrapeOwner {
    Page,
    Cli,
}

/// LIB-B33b: named works join the front of a live job, 「刮削全部」 adds to the back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrapePlacement {
    Front,
    Back,
}

pub struct ScrapeJobStart {
    pub job_id: String,
    pub created: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrapeStage {
    Metadata,
    Cover,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrapeDetail {
    pub title: String,
    pub code: String,
    pub performers: Vec<String>,
    pub release_date: String,
}
impl From<&ScrapeCandidate> for ScrapeDetail {
    fn from(hit: &ScrapeCandidate) -> Self {
        let metadata = &hit.metadata;
        Self {
            title: metadata.title.clone(),
            code: metadata.code.clone(),
            performers: metadata.actors.clone(),
            release_date: metadata.release_date.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrapeStageEvent {
    pub session_id: String,
    pub job_id: String,
    pub folder_id: String,
    pub attempt: u32,
    pub stage: ScrapeStage,
    pub detail: Option<ScrapeDetail>,
}

pub enum ScrapeJobEvent {
    Stage(ScrapeStageEvent),
    Outcome(ScrapeProgressEvent),
}

pub struct ScrapeStatus {
    pub job_id: String,
    pub total: u32,
    pub done: u32,
    pub matched: u32,
    pub waiting: u32,
}

pub struct ScrapeResultsPage {
    pub rows: Vec<ScrapeProgressEvent>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrapeCandidate {
    pub candidate_id: String,
    pub code: String,
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScrapeOutcome {
    Match(ScrapeCandidate),
    Choose(Vec<ScrapeCandidate>),
    NotFound,
    Failed(String),
}

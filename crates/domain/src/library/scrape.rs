use crate::transfers::TransferState;
use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ScrapeSourceKind {
    Dmm,
    JavDb,
    OnePondo,
    TenMusume,
    Pacopacomama,
    Carib,
    TokyoHot,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CoverSource {
    DmmOfficialHd,
    DmmProbed,
    MgstageOfficial,
    /// SCRX R8: the uncensored factory's own image, validated by
    /// `OfficialSiteCover` (https host allow-list, decodable JPEG, ≥400×225).
    OfficialSite,
    #[default]
    NoOfficialCover,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NfoMetadata {
    pub code: String,
    pub title: String,
    pub original_title: String,
    pub release_date: String,
    pub runtime_min: Option<u32>,
    pub plot: String,
    pub rating: Option<f64>,
    pub studio: String,
    pub label: String,
    pub series: String,
    pub directors: Vec<String>,
    pub tags: Vec<String>,
    pub actors: Vec<String>,
    pub actor_thumbs: std::collections::BTreeMap<String, String>,
    pub landscape: String,
    pub fanart: String,
    pub javdb_id: String,
    pub website: String,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct ScrapeDiff {
    pub additions: NfoMetadata,
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ScrapeCandidate {
    pub candidate_id: String,
    pub source: ScrapeSourceKind,
    pub metadata: NfoMetadata,
    pub cover: CoverSource,
    pub diff: ScrapeDiff,
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ScrapeOutcome {
    Matched(Box<ScrapeCandidate>),
    Ambiguous(Vec<ScrapeCandidate>),
    NotFound,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum WriteOpStep {
    Organize,
    Upload,
    Replace,
    Rename,
    Commit,
    Done,
    Failed,
}

#[derive(Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WriteFile {
    pub name: String,
    pub folder_id: String,
    pub sha1: String,
    pub entry_id: Option<String>,
    pub actor: Option<String>,
    pub request_id: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WriteOpPayload {
    pub root_id: String,
    pub video_id: Option<String>,
    pub candidate: ScrapeCandidate,
    pub overwrite_cover: bool,
    pub files: Vec<WriteFile>,
    pub prepared: bool,
    /// LIB-B20: a tag edit rewrites only `movie.nfo`; commit must keep the
    /// current work state and entity links.
    #[serde(default)]
    pub nfo_only: bool,
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WriteOp {
    pub op_id: String,
    pub folder_id: String,
    pub step: WriteOpStep,
    pub attempt: u32,
    pub payload: WriteOpPayload,
    pub error_code: Option<String>,
    pub updated_at: i64,
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WriteProgressEvent {
    pub folder_id: String,
    pub session_id: String,
    pub job_id: String,
    pub op_id: String,
    pub step: WriteOpStep,
    pub error_code: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ScrapeProgressEvent {
    pub session_id: String,
    pub job_id: String,
    pub folder_id: String,
    pub outcome: ScrapeOutcome,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadOutcome {
    Pending,
    Completed {
        entry_id: String,
        final_name: String,
    },
    Failed {
        code: String,
    },
    Cancelled,
}

impl UploadOutcome {
    pub fn from_state(
        state: TransferState,
        receipt: Option<(String, String)>,
        error: Option<String>,
    ) -> Self {
        match state {
            TransferState::Completed => match receipt {
                Some((entry_id, final_name)) => Self::Completed {
                    entry_id,
                    final_name,
                },
                None => Self::Failed {
                    code: "missing_receipt".into(),
                },
            },
            TransferState::Removed => Self::Cancelled,
            TransferState::Failed => Self::Failed {
                code: error.unwrap_or_else(|| "upload_failed".into()),
            },
            _ => Self::Pending,
        }
    }
}

impl std::fmt::Debug for UploadOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Pending => "Pending",
            Self::Completed { .. } => "Completed",
            Self::Failed { .. } => "Failed",
            Self::Cancelled => "Cancelled",
        })
    }
}

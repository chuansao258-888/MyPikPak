use super::CodeKind;
use mypikpak_domain::{
    error::DomainError,
    library::{
        EntityPage, EntitySort, FacetFilter, FacetValue, LibraryRoot, LibraryWork, TagDeleteResult,
        TagEditResult, TagRenameResult, WorkDetail, WorkSort,
    },
};

/// Outcome of one LIB-B02 sync pass. `rows_written` counts the storage rows
/// actually changed (F17 proof: a diff-free sync writes 0 rows).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncStats {
    pub discovered: u64,
    pub added: u64,
    pub rows_written: u64,
}

/// (works, next cursor, first-page total). L09: `total` is `None` after page 1.
pub type WorksPage = (Vec<LibraryWork>, Option<String>, Option<u64>);

/// SCRX R4: the largest video in a work folder (direct child, or one folder
/// deep), the file a subtitle is named after and queried by. SCRX-CR-8: the
/// subtitle is written next to the video, i.e. into its `parent_id` folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MainVideo {
    pub entry_id: String,
    pub parent_id: String,
    pub name: String,
    pub content_hash: Option<String>,
    pub size: Option<u64>,
}

/// SCRX R1: the states of `library_subtitle_jobs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubtitleJobState {
    Pending,
    Running,
    Done,
    None,
    Failed,
}

impl SubtitleJobState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Done => "done",
            Self::None => "none",
            Self::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "pending" => Self::Pending,
            "running" => Self::Running,
            "done" => Self::Done,
            "none" => Self::None,
            "failed" => Self::Failed,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtitleJob {
    pub folder_id: String,
    pub state: SubtitleJobState,
    pub source: Option<String>,
    pub lang: Option<String>,
    pub attempts: u32,
    pub error_code: Option<String>,
}

/// The mutable columns a worker cycle writes; borrowing keeps the store call
/// small (SCRX R1).
pub struct SubtitleJobUpdate<'a> {
    pub state: SubtitleJobState,
    pub source: Option<&'a str>,
    pub lang: Option<&'a str>,
    pub attempts: u32,
    pub error_code: Option<&'a str>,
}

pub trait LibraryStore: Send + Sync {
    fn now_ms(&self) -> i64;
    fn roots(&self, account: &str) -> Result<Vec<LibraryRoot>, DomainError>;
    fn import_roots(
        &self,
        account: &str,
        root_ids: &[String],
        now_ms: i64,
    ) -> Result<(usize, usize, usize), DomainError>;
    fn remove_root(&self, account: &str, root_id: &str) -> Result<(), DomainError>;
    fn roots_contains(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<String>, DomainError>;
    fn merge_count(&self, account: &str, folder_ids: &[String]) -> Result<u32, DomainError>;
    /// L09: `total` is counted only for the first page (`after` is `None`);
    /// later cursor pages return `None` and the UI keeps the first page total.
    fn works_page(
        &self,
        account: &str,
        filter: &FacetFilter,
        sort: WorkSort,
        after: Option<&str>,
        limit: u32,
    ) -> Result<WorksPage, DomainError>;
    fn facets(
        &self,
        account: &str,
        filter: &FacetFilter,
        kind: &str,
        query: Option<&str>,
        limit: u32,
    ) -> Result<Vec<FacetValue>, DomainError>;
    fn entities_page(
        &self,
        account: &str,
        kind: &str,
        sort: EntitySort,
        after: Option<&str>,
        query: Option<&str>,
        limit: u32,
    ) -> Result<EntityPage, DomainError>;
    fn work_detail(&self, account: &str, folder_id: &str) -> Result<WorkDetail, DomainError>;
    /// L31: one call for a batch of works (at most 500 folder IDs).
    fn work_details(
        &self,
        account: &str,
        folder_ids: &[String],
    ) -> Result<Vec<WorkDetail>, DomainError>;
    fn tags_edit(
        &self,
        account: &str,
        folder_ids: &[String],
        add: &[String],
        remove: &[i64],
        now_ms: i64,
    ) -> Result<TagEditResult, DomainError>;
    fn tag_rename(
        &self,
        account: &str,
        entity_id: i64,
        name: &str,
        confirm_merge: bool,
        now_ms: i64,
    ) -> Result<TagRenameResult, DomainError>;
    fn tag_delete(
        &self,
        account: &str,
        entity_id: i64,
        now_ms: i64,
    ) -> Result<TagDeleteResult, DomainError>;
    fn set_manual_code(
        &self,
        account: &str,
        folder_id: &str,
        code: Option<&str>,
        now_ms: i64,
    ) -> Result<(), DomainError>;
    fn sync_now(&self, account: &str) -> Result<SyncStats, DomainError>;
    fn sync_parents(
        &self,
        account: &str,
        _parent_ids: &[String],
    ) -> Result<SyncStats, DomainError> {
        self.sync_now(account)
    }
    fn upsert_write_op(&self, account: &str, op: &WriteOp) -> Result<(), DomainError>;
    fn get_write_op(&self, account: &str, id: &str) -> Result<Option<WriteOp>, DomainError>;
    fn list_incomplete(&self, account: &str) -> Result<Vec<WriteOp>, DomainError>;
    fn delete_write_op(&self, account: &str, id: &str) -> Result<(), DomainError>;
    fn get_dmm_prefix(&self, label: &str) -> Result<Option<String>, DomainError>;
    fn put_dmm_prefix(&self, label: &str, prefix: &str, now: i64) -> Result<(), DomainError>;
    fn list_removed_values(
        &self,
        account: &str,
        folder: &str,
    ) -> Result<Vec<(String, String)>, DomainError>;
    fn add_removed_value(
        &self,
        account: &str,
        folder: &str,
        kind: &str,
        value: &str,
        now: i64,
    ) -> Result<(), DomainError>;
    fn remove_removed_value(
        &self,
        account: &str,
        folder: &str,
        kind: &str,
        value: &str,
    ) -> Result<(), DomainError>;
    fn find_actor_avatar(&self, account: &str, name: &str) -> Result<Option<String>, DomainError>;
    fn set_actor_avatar(&self, account: &str, name: &str, entry: &str) -> Result<(), DomainError>;
    fn write_target(
        &self,
        account: &str,
        folder: &str,
    ) -> Result<(String, Option<String>), DomainError>;
    fn work_metadata(&self, account: &str, folder: &str) -> Result<NfoMetadata, DomainError>;
    /// Stored factory family of the effective code (CR-1). `None` when the row
    /// predates 0027 or the code has no kind; the router then classifies the
    /// code itself.
    fn work_code_kind(&self, account: &str, folder: &str) -> Result<Option<String>, DomainError>;
    fn commit_work_metadata(&self, account: &str, op: &WriteOp) -> Result<(), DomainError>;
    fn update_nfo_import(
        &self,
        account: &str,
        item: &NfoItem,
        metadata: Option<&NfoMetadata>,
    ) -> Result<(), DomainError>;
    fn pending_nfos(&self, account: &str) -> Result<Vec<NfoItem>, DomainError>;

    /// SCRX R4: the work's main video (largest video, one folder deep).
    fn main_video(&self, account: &str, folder: &str) -> Result<Option<MainVideo>, DomainError>;
    /// SCRX R1: upsert a `pending` subtitle job for the folder.
    fn subtitle_enqueue(&self, account: &str, folder: &str, now_ms: i64)
    -> Result<(), DomainError>;
    /// SCRX R2: on worker start, crashed `running` rows return to `pending`.
    fn subtitle_reset_running(&self, account: &str) -> Result<(), DomainError>;
    /// SCRX R2: claim the oldest `pending` job (marks it `running`).
    fn subtitle_next_pending(&self, account: &str) -> Result<Option<SubtitleJob>, DomainError>;
    fn subtitle_set(
        &self,
        account: &str,
        folder: &str,
        update: &SubtitleJobUpdate<'_>,
        now_ms: i64,
    ) -> Result<(), DomainError>;
    fn subtitle_jobs(
        &self,
        account: &str,
        folders: &[String],
    ) -> Result<Vec<SubtitleJob>, DomainError>;
}
use mypikpak_domain::library::{NfoMetadata, WriteOp};
#[derive(Clone)]
pub struct NfoItem {
    pub folder_id: String,
    pub entry_id: String,
    pub modified_at: Option<i64>,
    pub size: Option<u64>,
}
pub type LibraryFuture<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, DomainError>> + Send + 'a>>;
use crate::playback::TextBytes;
use mypikpak_domain::{
    library::{ScrapeCandidate, UploadOutcome},
    transfers::SourceGrantId,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Site {
    Dmm,
    JavDb,
    Mgstage,
    OnePondo,
    TenMusume,
    Pacopacomama,
    Carib,
    TokyoHot,
    Xunlei,
    SubtitleCat,
}
impl Site {
    pub const COUNT: usize = 10;
    pub const ALL: [Site; Self::COUNT] = [
        Site::Dmm,
        Site::JavDb,
        Site::Mgstage,
        Site::OnePondo,
        Site::TenMusume,
        Site::Pacopacomama,
        Site::Carib,
        Site::TokyoHot,
        Site::Xunlei,
        Site::SubtitleCat,
    ];
}
#[derive(Clone)]
pub struct HttpRequest {
    pub site: Site,
    pub url: String,
    pub json: Option<serde_json::Value>,
    pub no_redirect: bool,
}
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    /// Redirect target from 301/302/303/307/308 responses; `None` otherwise.
    pub location: Option<String>,
}
pub trait ScrapeHttp: Send + Sync {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse>;
}
pub trait ScrapeSource: Send + Sync {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>>;
    /// Dispatch on the stored factory kind when the row has one (CR-1). Sources
    /// that do not branch by kind simply search the code.
    fn lookup_kind<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
        _kind: Option<CodeKind>,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        self.lookup(http, code)
    }
}
pub trait CoverResolver: Send + Sync {
    /// FB-05: start one preview run; stateful resolvers reset per-run breakers here.
    fn begin_run(&self) {}
    fn resolve<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        store: &'a dyn LibraryStore,
        candidate: &'a mut ScrapeCandidate,
    ) -> LibraryFuture<'a, ()>;
    fn image<'a>(&'a self, http: &'a dyn ScrapeHttp, url: &'a str) -> LibraryFuture<'a, Vec<u8>>;
}
pub trait NfoContentReader: Send + Sync {
    fn read<'a>(&'a self, account: &'a str, entry: &'a str) -> LibraryFuture<'a, TextBytes>;
}
/// Host stores bytes at staging/library/<sha1>/<name>. Only the digest survives restart.
pub trait StagingPort: Send + Sync {
    fn stage<'a>(&'a self, name: &'a str, bytes: Vec<u8>) -> LibraryFuture<'a, String>;
    fn grant<'a>(
        &'a self,
        session: &'a str,
        sha1: &'a str,
        formal_name: &'a str,
        temp_name: &'a str,
    ) -> LibraryFuture<'a, SourceGrantId>;
    /// SCRX R3: delete a staged digest's file after the subtitle upload. A
    /// no-op by default so existing fakes stay valid.
    fn discard<'a>(&'a self, _sha1: &'a str) -> LibraryFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}
#[derive(Clone)]
pub struct CloudEntry {
    pub id: String,
    pub name: String,
    pub sha1: String,
    pub folder: bool,
}
/// The host fences all calls by session and supplies fully paginated listings.
pub trait CloudWritePort: Send + Sync {
    fn list<'a>(&'a self, session: &'a str, folder: &'a str) -> LibraryFuture<'a, Vec<CloudEntry>>;
    fn create_folder<'a>(
        &'a self,
        session: &'a str,
        parent: &'a str,
        name: &'a str,
    ) -> LibraryFuture<'a, String>;
    fn move_video<'a>(
        &'a self,
        session: &'a str,
        entry: &'a str,
        folder: &'a str,
    ) -> LibraryFuture<'a, ()>;
    fn enqueue<'a>(
        &'a self,
        session: &'a str,
        folder: &'a str,
        request: &'a str,
        grant: SourceGrantId,
    ) -> LibraryFuture<'a, ()>;
    /// Wait for settlement notification and re-read TransferService::upload_outcome.
    fn upload_outcome<'a>(
        &'a self,
        account: &'a str,
        request: &'a str,
    ) -> LibraryFuture<'a, UploadOutcome>;
    fn trash<'a>(&'a self, session: &'a str, entry: &'a str) -> LibraryFuture<'a, ()>;
    fn rename<'a>(
        &'a self,
        session: &'a str,
        entry: &'a str,
        name: &'a str,
    ) -> LibraryFuture<'a, ()>;
}

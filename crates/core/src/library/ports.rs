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

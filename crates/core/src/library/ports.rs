use super::CodeKind;
use mypikpak_domain::{
    error::DomainError,
    library::{
        EntityPage, EntitySort, FacetFilter, FacetValue, LibraryRoot, LibraryWork,
        OrganizeChildren, OrganizeIndexEntry, OrganizeJournalEntry, OrganizeRun, OrganizeRunStatus,
        TagDeleteResult, TagEditResult, TagRenameResult, WorkDetail, WorkSort,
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

/// APH-R3: one actor whose photo is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingPhotoActor {
    pub entity_id: i64,
    pub name: String,
    pub work_count: u64,
}

/// APH-R4: one visible work of an actor with its effective code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhotoWorkCode {
    pub entity_id: i64,
    pub code: String,
    pub code_kind: Option<String>,
}

/// APH-R3/R4: a stored `ok` actor photo joined to its entity id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorPhotoRow {
    pub entity_id: i64,
    pub photo_at: i64,
    pub image: Vec<u8>,
}

/// APH-R1 / F-07: the address metadata of a stored `ok` actor photo, without
/// the picture bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorPhotoRef {
    pub entity_id: i64,
    pub photo_at: i64,
}

/// APH-R4/R5: one actor name and the site photo address for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhotoActor {
    pub name: String,
    /// Site photo address kept inside the source/core boundary; never stored
    /// in NfoMetadata or exposed in a DTO.
    pub photo: String,
}

/// The JavDB answer for one code. A closed door or an allowance skip leaves
/// unmatched actors missing; only the former reports a closed door.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkPhotos {
    pub actors: Vec<PhotoActor>,
    pub javdb_closed: bool,
    pub javdb_skipped: bool,
}

/// APH-R4/R5: public-site actor photo lookup and fetch. Core gains no scrape
/// dependency; the host wires the scrape implementation.
///
/// `InvalidInput` for a name: the source cannot search that name and was not
/// asked, which counts as "has no photo".
pub trait PhotoSources: Send + Sync {
    fn work_photos<'a>(
        &'a self,
        code: &'a str,
        kind: Option<CodeKind>,
    ) -> LibraryFuture<'a, WorkPhotos>;
    /// LC-98 R1: DMM is asked first by performer name, once per performer and
    /// for every kind of number.
    // reuse-ignore: the DMM request of the port; Lookup::dmm_actor asks once per performer
    fn dmm_photo_of<'a>(&'a self, name: &'a str) -> LibraryFuture<'a, Option<PhotoActor>>;
    // reuse-ignore: APH-R5 photo-byte port; unrelated to the server subtitle link reader's fetch
    fn fetch<'a>(&'a self, photo: &'a str) -> LibraryFuture<'a, Vec<u8>>;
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

/// LC-80: what the listing of a work folder does not say about its cover.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoverHints {
    /// `None` while the index does not have the folder.
    pub folder_name: Option<String>,
    /// The picture of 设为封面, by entry id.
    pub chosen: Option<String>,
    /// The cover by the index, which is what the wall shows.
    pub shown: Option<OldCover>,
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
    /// LIB-B73: gives the stored tags of the account their one name; returns the changed rows.
    fn merge_tag_names(&self, _account: &str) -> Result<u64, DomainError> {
        Ok(0)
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
    /// `fanart` is the name of the cover in the folder (LC-80), empty without one.
    fn work_metadata(&self, account: &str, folder: &str) -> Result<NfoMetadata, DomainError>;
    fn cover_hints(&self, account: &str, folder: &str) -> Result<CoverHints, DomainError>;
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
    fn subtitle_claim_next(&self, account: &str) -> Result<Option<SubtitleJob>, DomainError>;
    fn subtitle_set(
        &self,
        account: &str,
        folder: &str,
        update: &SubtitleJobUpdate<'_>,
        now_ms: i64,
    ) -> Result<(), DomainError>;
    // reuse-ignore: SPC-B01/B03 one statement across this job and every waiting one
    /// SPC-B01/B03: mark this job and every pending one failed with this code in one statement.
    /// LC-96 R2: the answer is every job that it failed.
    fn subtitle_fail_quota(
        &self,
        account: &str,
        folder: &str,
        error_code: &str,
        now_ms: i64,
    ) -> Result<Vec<SubtitleJob>, DomainError>;
    fn subtitle_jobs(
        &self,
        account: &str,
        folders: &[String],
    ) -> Result<Vec<SubtitleJob>, DomainError>;

    /// APH-R3: actors missing a photo under the one missing predicate.
    fn missing_photo_actors(
        &self,
        account: &str,
        now_ms: i64,
        limit: u32,
    ) -> Result<Vec<MissingPhotoActor>, DomainError>;
    /// APH-R3: the same missing predicate as a count.
    fn missing_photo_count(&self, account: &str, now_ms: i64) -> Result<u64, DomainError>;
    /// APH-R4: up to three visible works per actor, newest first, with the
    /// effective code (`coalesce(manual_code, code)`).
    fn photo_work_codes(
        &self,
        account: &str,
        entity_ids: &[i64],
    ) -> Result<Vec<PhotoWorkCode>, DomainError>;
    /// APH-R3: upsert; a `none` row never replaces `ok`, an older `checked_at`
    /// never replaces a newer one.
    fn save_actor_photo(
        &self,
        account: &str,
        folded_name: &str,
        state: &str,
        checked_at: i64,
        work_count: u64,
        image: Option<&[u8]>,
    ) -> Result<(), DomainError>;
    /// APH-R3: bytes of one stored `ok` photo.
    fn actor_photo(&self, account: &str, folded_name: &str)
    -> Result<Option<Vec<u8>>, DomainError>;
    /// LC-98 R2: whether this performer already has a stored `ok` photo.
    fn has_actor_photo(&self, _account: &str, _folded_name: &str) -> Result<bool, DomainError> {
        Ok(false)
    }
    // reuse-ignore: the store row with the picture bytes; actor_photo_urls is the service call without them
    /// APH-R1: stored `ok` photos for visible entity ids (with `photoAt`).
    fn actor_photos(
        &self,
        account: &str,
        entity_ids: &[i64],
    ) -> Result<Vec<ActorPhotoRow>, DomainError>;
    /// APH-R1 / F-07: stored `ok` photo addresses for visible entity ids,
    /// without reading the picture bytes.
    // reuse-ignore: store port that answers which photos are current; actor_photo_urls is the service method that turns them into addresses
    fn actor_photo_refs(
        &self,
        account: &str,
        entity_ids: &[i64],
    ) -> Result<Vec<ActorPhotoRef>, DomainError>;
    /// APH-R9: remove rows whose actor no longer exists with `work_count > 0`.
    fn prune_actor_photos(&self, account: &str) -> Result<(), DomainError>;

    /// LIB-B37: the one active search-index generation of the account.
    fn organize_read_generation(&self, _account: &str) -> Result<Option<i64>, DomainError> {
        Ok(None)
    }
    /// LIB-B37: children of one folder in the active generation plus whether
    /// that folder was indexed completely.
    fn organize_children(
        &self,
        _account: &str,
        _generation: i64,
        _parent_id: &str,
    ) -> Result<OrganizeChildren, DomainError> {
        Ok(OrganizeChildren {
            complete: false,
            entries: Vec::new(),
        })
    }
    /// LIB-B34/B37: one folder path from the folder itself up to the root.
    fn organize_read_path(
        &self,
        _account: &str,
        _generation: i64,
        _id: &str,
    ) -> Result<Vec<OrganizeIndexEntry>, DomainError> {
        Ok(Vec::new())
    }
    /// LIB-B34/B37: index rows by id within one generation.
    fn organize_read_nodes(
        &self,
        _account: &str,
        _generation: i64,
        _ids: &[String],
    ) -> Result<Vec<OrganizeIndexEntry>, DomainError> {
        Ok(Vec::new())
    }
    /// LIB-B41: folders among these that already carry library metadata.
    fn organize_read_metadata_folders(
        &self,
        _account: &str,
        _folder_ids: &[String],
    ) -> Result<Vec<String>, DomainError> {
        Ok(Vec::new())
    }
    /// LIB-B70: the indexed folders among these without complete coverage.
    fn organize_uncovered_folders(
        &self,
        _account: &str,
        _folder_ids: &[String],
    ) -> Result<Vec<String>, DomainError> {
        Ok(Vec::new())
    }
    /// LIB-B38: current active-generation rows for the run's entries.
    fn organize_current_entries(
        &self,
        _account: &str,
        _ids: &[String],
    ) -> Result<Vec<OrganizeIndexEntry>, DomainError> {
        Ok(Vec::new())
    }
    fn organize_insert_run(
        &self,
        _account: &str,
        _run: &OrganizeRun,
        _entries: &[OrganizeJournalEntry],
    ) -> Result<(), DomainError> {
        Ok(())
    }
    fn organize_save_run(
        &self,
        _account: &str,
        _run_id: &str,
        _status: OrganizeRunStatus,
        _error_code: Option<&str>,
        _finished_at: Option<i64>,
        _updated_at: i64,
    ) -> Result<(), DomainError> {
        Ok(())
    }
    /// LIB-B45: record that a rate-limited run or undo goes on at `resume_at`.
    // reuse-ignore: store port recording the rate-limit wait; OrganizeRun is the run record
    fn organize_set_wait(
        &self,
        _account: &str,
        _run_id: &str,
        _error_code: Option<&str>,
        _resume_at: Option<i64>,
        _updated_at: i64,
    ) -> Result<(), DomainError> {
        Ok(())
    }
    /// ORG-12(d): drop finished runs and their journal except `keep_run_id`.
    fn organize_prune_finished_runs(
        &self,
        _account: &str,
        _keep_run_id: &str,
    ) -> Result<(), DomainError> {
        Ok(())
    }
    fn organize_get_run(
        &self,
        _account: &str,
        _run_id: &str,
    ) -> Result<Option<OrganizeRun>, DomainError> {
        Ok(None)
    }
    fn organize_get_run_for_plan(
        &self,
        _account: &str,
        _plan_id: &str,
    ) -> Result<Option<OrganizeRun>, DomainError> {
        Ok(None)
    }
    fn organize_list_runs(&self, _account: &str) -> Result<Vec<OrganizeRun>, DomainError> {
        Ok(Vec::new())
    }
    fn organize_list_entries(
        &self,
        _account: &str,
        _run_id: &str,
    ) -> Result<Vec<OrganizeJournalEntry>, DomainError> {
        Ok(Vec::new())
    }
    fn organize_save_entry(
        &self,
        _account: &str,
        _entry: &OrganizeJournalEntry,
    ) -> Result<(), DomainError> {
        Ok(())
    }
    /// LIB-B44: one transaction for the Pending rows of a batch request.
    // reuse-ignore: batched store port; organize_save_entry is the single-row port
    fn organize_save_entries(
        &self,
        _account: &str,
        _entries: &[OrganizeJournalEntry],
    ) -> Result<(), DomainError> {
        Ok(())
    }
}
use mypikpak_domain::library::{NfoMetadata, OldCover, WriteOp};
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
    library::{ScrapeCandidate, ScrapeSourceKind, UploadOutcome},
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
    /// COV-2 c / SRC-M1: the site of a maker, for data and covers.
    KnightsVisual,
    JavLibrary,
    Fc2,
    CaribPr,
    H4610,
}
impl Site {
    pub const COUNT: usize = 15;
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
        Site::KnightsVisual,
        Site::JavLibrary,
        Site::Fc2,
        Site::CaribPr,
        Site::H4610,
    ];
}
#[derive(Clone)]
pub struct HttpRequest {
    pub site: Site,
    pub url: String,
    pub json: Option<serde_json::Value>,
    pub no_redirect: bool,
    /// Whether the transport may retry this request (defaults to today's
    /// LIB-B13 policy).
    pub retry: bool,
    /// Optional body cap; `None` keeps the transport's existing limit.
    pub max_bytes: Option<usize>,
}
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    /// Redirect target from 301/302/303/307/308 responses; `None` otherwise.
    pub location: Option<String>,
}
/// SRC-M1: how long one step of a look-up may take, waits for a lane not counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepTime {
    /// This many milliseconds from now on.
    Share(u64),
    /// Until only this many milliseconds of the look-up are left.
    Leaves(u64),
}
pub trait ScrapeHttp: Send + Sync {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse>;

    fn ready(&self, _site: Site) -> LibraryFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    /// SRC-M1: runs one step within its time. A step that runs out of time is
    /// dropped and gives `Ok`, so the caller sets what that means beforehand.
    fn step<'a>(&'a self, time: StepTime, work: LibraryFuture<'a, ()>) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            tokio::time::timeout(super::scrape::budget::step_duration(time), work)
                .await
                .unwrap_or(Ok(()))
        })
    }

    fn cover_budget<'a>(&'a self, work: LibraryFuture<'a, ()>) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            tokio::time::timeout(super::scrape::budget::cover_duration(), work)
                .await
                .unwrap_or(Ok(()))
        })
    }
}
/// APH-R6 / LIB-B13 / F-13: monotonic source for scrape access policies (the
/// JavDB door and its 1 h reopen). Desktop wires one adapter over the monotonic
/// clock; tests inject a manual clock.
pub trait ScrapeClock: Send + Sync {
    fn now_ms(&self) -> u64;
}
pub trait ScrapeObserver: Send + Sync {
    fn first_detail(&self, _hit: &ScrapeCandidate) {}
    fn primary_done(&self) {}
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
    // reuse-ignore: the default for a source without an early detail; the site cache calls it.
    fn lookup_observed<'a>(
        &'a self,
        lookup: super::scrape::ScrapeLookup<'a>,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            let hits = self
                .lookup_kind(lookup.http, lookup.code, lookup.kind)
                .await?;
            if let [hit] = hits.as_slice()
                && !hit.metadata.title.is_empty()
            {
                lookup.observer.first_detail(hit);
            }
            Ok(hits)
        })
    }
    /// SRC-M1: whether this source can have the work at all; `false` asks nothing.
    fn serves(&self, _code: &str) -> bool {
        true
    }
    fn answer_site(&self, _kind: CodeKind) -> Option<Site> {
        None
    }
    fn admission_route(&self, kind: CodeKind) -> Option<Site> {
        self.answer_site(kind)
    }
    /// LC-60: the source behind a `ScrapeSourceUnavailable` of this lookup. The
    /// other sources fail like a network and never refuse, so they give none.
    fn refusing_source(&self) -> Option<ScrapeSourceKind> {
        None
    }
    fn begin_lookup(&self) -> Option<Box<dyn Send>> {
        None
    }
    fn retry_after_ms(&self) -> Option<u64> {
        None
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
    pub width: Option<u32>,
    pub height: Option<u32>,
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
        folder: Option<&'a str>,
        request: &'a str,
        grant: SourceGrantId,
    ) -> LibraryFuture<'a, ()>;
    /// Wait for settlement notification and re-read TransferService::upload_outcome.
    fn upload_outcome<'a>(
        &'a self,
        account: &'a str,
        request: &'a str,
    ) -> LibraryFuture<'a, UploadOutcome>;
    /// SAI-R6: `None` when the queue has no task with this request id;
    /// `Some(UploadOutcome::Pending)` while it is still under way.
    fn find_upload<'a>(
        &'a self,
        _account: &'a str,
        _request: &'a str,
    ) -> LibraryFuture<'a, Option<UploadOutcome>> {
        Box::pin(async { Ok(None) })
    }
    fn trash<'a>(&'a self, session: &'a str, entry: &'a str) -> LibraryFuture<'a, ()>;
    fn rename<'a>(
        &'a self,
        session: &'a str,
        entry: &'a str,
        name: &'a str,
    ) -> LibraryFuture<'a, ()>;
}

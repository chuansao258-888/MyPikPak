//! My-shares management: SHR-01/02/03/04 mapped onto the `ShareRemote` port.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

use mypikpak_core::share::{ShareFuture, ShareRemote};
use mypikpak_domain::{
    drive::{BatchItemResult, EntryId},
    error::DomainError,
    session::AccountScope,
    share::{
        CreatedShare, ShareDetail, ShareExpiration, ShareId, ShareListCounts, ShareListLink,
        ShareListPage, ShareListQuery, ShareStatus, ShareStatusFilter,
    },
    time::CalendarDate,
};
use serde_json::{Value, json};

use crate::ops::client::{add_query, request, string_ids, succeeded_item};
use crate::transport::{ApiTransport, Sleeper};
use crate::wire::share::{
    ShareRowWire, decode_share_create, decode_share_list, row_to_passcode, row_to_record,
    row_to_share_url,
};

use super::drive_read::PikPakDrive;

const SHARE_PAGE_SIZE: &str = "100";
/// `get` has no per-share endpoint (SHR-03 is the only list): the page walk
/// over my shares is bounded to this many pages before the share counts as
/// missing.
pub const GET_SHARE_PAGE_CAP: usize = crate::transport::tuning::GET_SHARE_PAGE_CAP;

/// Local UTC offset in seconds for formatting custom share expiration dates
/// (`YYYY-MM-DDT23:59:59.000±HH:MM`).
pub trait LocalOffset: Send + Sync {
    fn offset_secs(&self, date: CalendarDate) -> i32;
}

/// Deterministic UTC (`0`) default when no platform offset is injected.
pub(crate) struct UtcOffset;

impl LocalOffset for UtcOffset {
    fn offset_secs(&self, _date: CalendarDate) -> i32 {
        0
    }
}

/// Domain expiration onto the SHR-01 wire body (API-I38):
/// `Forever` -> `expiration_days: -1`, `Preset` -> `expiration_days: 7|14|30`,
/// `Custom` -> `expiration_at` only (no `expiration_days`).
fn create_expiration_body(
    mut body: Value,
    expiration: &ShareExpiration,
    local_offset_secs: impl FnOnce(CalendarDate) -> i32,
) -> Value {
    match expiration {
        ShareExpiration::Forever => {
            body["expiration_days"] = json!(-1);
        }
        ShareExpiration::Preset { days } => {
            body["expiration_days"] = json!(days.as_i64());
        }
        ShareExpiration::Custom { date } => {
            let offset = local_offset_secs(*date);
            body["expiration_at"] = json!(date.format_end_of_day_ms(offset));
        }
    }
    body
}

fn update_expiration_body(
    id: &ShareId,
    expiration: &ShareExpiration,
    unix_seconds: i64,
    local_offset_secs: impl Fn(CalendarDate) -> i32,
) -> Value {
    let expiration_at = match expiration {
        ShareExpiration::Forever => "-1".to_owned(),
        ShareExpiration::Preset { days } => {
            let utc_date = CalendarDate::from_local_unix_seconds(unix_seconds, 0);
            let initial_offset = local_offset_secs(utc_date);
            let local_date = CalendarDate::from_local_unix_seconds(unix_seconds, initial_offset);
            let today =
                CalendarDate::from_local_unix_seconds(unix_seconds, local_offset_secs(local_date));
            let date = today.add_days(days.as_i64());
            date.format_end_of_day_ms(local_offset_secs(date))
        }
        ShareExpiration::Custom { date } => date.format_end_of_day_ms(local_offset_secs(*date)),
    };
    json!({ "share_id": id.0, "expiration_at": expiration_at })
}

impl<T: ApiTransport, S: Sleeper> PikPakDrive<T, S> {
    /// One `GET /drive/v1/share/list` page (SHR-03: the collection key is
    /// `data[]`). A returned token identical to the requesting token is the
    /// server echoing its own cursor back (PV-05): invalid response.
    pub(crate) async fn share_page(
        &self,
        cursor: Option<&str>,
    ) -> Result<(Vec<ShareRowWire>, Option<String>), DomainError> {
        let mut query = vec![
            ("limit".to_owned(), SHARE_PAGE_SIZE.to_owned()),
            ("thumbnail_size".to_owned(), "SIZE_SMALL".to_owned()),
        ];
        if let Some(token) = cursor {
            add_query(&mut query, "page_token", token);
        }
        let response = self
            .client
            .read(request("GET", "/drive/v1/share/list", query, None))
            .await?;
        let page =
            decode_share_list(&response.body).map_err(|_| DomainError::DriveInvalidResponse)?;
        let next = page.next_page_token.filter(|token| !token.is_empty());
        if cursor.is_some_and(|cursor| next.as_deref() == Some(cursor)) {
            return Err(DomainError::DriveInvalidResponse);
        }
        Ok((page.data.unwrap_or_default(), next))
    }

    /// SHR-01: with a password the link is an `encryptedlink` requiring the
    /// code, otherwise a plain `publiclink`.
    pub(crate) async fn share_create(
        &self,
        ids: &[EntryId],
        expiration: &ShareExpiration,
        password: bool,
    ) -> Result<CreatedShare, DomainError> {
        let body = create_expiration_body(
            json!({
                "file_ids": string_ids(ids),
                "share_to": if password { "encryptedlink" } else { "publiclink" },
                "pass_code_option": if password { "REQUIRED" } else { "NOT_REQUIRED" },
            }),
            expiration,
            |date| self.local_offset.offset_secs(date),
        );
        let response = self
            .client
            .send_write(request("POST", "/drive/v1/share", vec![], Some(body)))
            .await?;
        let created =
            decode_share_create(&response.body).map_err(|_| DomainError::MutationUnknown)?;
        let Some(share_id) = created.share_id() else {
            // Rejected files with no created share is a definite failure; a
            // malformed acceptance still leaves the mutation unknown.
            if created.has_error_files() {
                return Err(DomainError::InvalidInput);
            }
            return Err(DomainError::MutationUnknown);
        };
        Ok(CreatedShare {
            record: mypikpak_domain::share::ShareRecord {
                id: ShareId(share_id.to_owned()),
                // PV-18: write answers carry no display name; core fills it
                // from the request capture.
                name: String::new(),
                status: ShareStatus::Active,
                expiration_display_label: Some(expiration.status_label()),
                status_label: None,
                created_at: None,
                modified_at: None,
                size_bytes: None,
                view_count: None,
                save_count: None,
                follower_count: None,
                file_count: Some(ids.len() as u64),
                // SHR-01 write answers carry no `file_kind`; the list re-read
                // supplies it.
                entry_kind: None,
            },
            share_url: created.share_url.clone().unwrap_or_default(),
            passcode: created.pass_code.clone().filter(|code| !code.is_empty()),
        })
    }

    /// SHR-03: one server page, status-filtered and sorted client-side
    /// (server filters on this list are rejected, and `Modified` has no
    /// server field so it keeps the created order).
    pub(crate) async fn share_list(
        &self,
        query: &ShareListQuery,
    ) -> Result<ShareListPage, DomainError> {
        let (rows, next) = self.share_page(query.cursor.as_deref()).await?;
        let mut links = HashMap::new();
        let records: Vec<_> = rows
            .iter()
            .map(|row| {
                let record = row_to_record(row);
                let share_url = row_to_share_url(row);
                if !share_url.is_empty() {
                    links.insert(
                        record.id.clone(),
                        ShareListLink {
                            share_url,
                            pass_code: row_to_passcode(row),
                        },
                    );
                }
                record
            })
            .collect();
        let counts = (query.cursor.is_none() && next.is_none()).then(|| ShareListCounts {
            all: records.len() as u64,
            active: records
                .iter()
                .filter(|record| record.status == ShareStatus::Active)
                .count() as u64,
            expired: records
                .iter()
                .filter(|record| record.status == ShareStatus::Expired)
                .count() as u64,
        });
        let mut items: Vec<_> = records
            .into_iter()
            .filter(|record| match query.filter {
                ShareStatusFilter::All => true,
                ShareStatusFilter::Active => record.status == ShareStatus::Active,
                ShareStatusFilter::Expired => record.status == ShareStatus::Expired,
            })
            .collect();
        items.sort_by(|left, right| {
            let ordered = match (left.created_at.as_deref(), right.created_at.as_deref()) {
                (Some(left), Some(right)) => right.cmp(left),
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
            };
            ordered.then_with(|| left.id.0.cmp(&right.id.0))
        });
        Ok(ShareListPage {
            items,
            next_cursor: next,
            counts,
            links,
        })
    }

    /// SHR-03 page walk until the id appears: there is no per-share detail
    /// endpoint for my shares. A token seen before means the server is
    /// cycling pages: invalid response; exhaustion is `ShareNotFound`
    /// (PV3-07, matching the fake and the core ports).
    pub(crate) async fn share_get(&self, id: &ShareId) -> Result<ShareDetail, DomainError> {
        let mut cursor = None;
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for _ in 0..GET_SHARE_PAGE_CAP {
            let (rows, next) = self.share_page(cursor.as_deref()).await?;
            if let Some(row) = rows.iter().find(|row| row.share_id == id.0) {
                return Ok(CreatedShare {
                    record: row_to_record(row),
                    share_url: row_to_share_url(row),
                    passcode: row_to_passcode(row),
                });
            }
            let Some(token) = next else {
                return Err(DomainError::ShareNotFound);
            };
            if !seen.insert(token.clone()) {
                return Err(DomainError::DriveInvalidResponse);
            }
            cursor = Some(token);
        }
        Err(DomainError::ShareNotFound)
    }

    /// SHR-02 (API-I41): PATCH sends only `share_id` and `expiration_at`.
    /// The answer only proves acceptance (`data` present); the trustworthy
    /// detail comes from reading the list back. Any failure of that read is
    /// `MutationUnknown` — the patch already reached the server, so it must
    /// never surface as a definite failure (PV2-11).
    pub(crate) async fn share_update(
        &self,
        id: &ShareId,
        expiration: &ShareExpiration,
    ) -> Result<ShareDetail, DomainError> {
        let body = update_expiration_body(id, expiration, self.clock.now_secs() as i64, |date| {
            self.local_offset.offset_secs(date)
        });
        let response = self
            .client
            .send_write(request("PATCH", "/drive/v1/share", vec![], Some(body)))
            .await
            .map_err(|error| match error {
                DomainError::DriveNotFound => DomainError::ShareNotFound,
                other => other,
            })?;
        if !response.body.get("data").is_some_and(Value::is_object) {
            return Err(DomainError::MutationUnknown);
        }
        self.share_get(id)
            .await
            .map_err(|_| DomainError::MutationUnknown)
    }

    /// SHR-04: `share:batchDelete` applies synchronously (200 `{}`), so a
    /// 2xx chunk marks every id succeeded; chunking and the ambiguous-chunk
    /// stop are `run_batch` (PV-16/PV-17).
    pub(crate) async fn share_revoke(
        &self,
        ids: &[ShareId],
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let entries: Vec<EntryId> = ids.iter().map(|id| EntryId(id.0.clone())).collect();
        self.client
            .run_batch(&entries, |chunk| async move {
                let request = request(
                    "POST",
                    "/drive/v1/share:batchDelete",
                    vec![],
                    Some(json!({ "ids": string_ids(chunk) })),
                );
                self.client.send_write(request).await?;
                Ok(chunk.iter().map(succeeded_item).collect())
            })
            .await
    }
}

impl<T: ApiTransport, S: Sleeper> ShareRemote for PikPakDrive<T, S> {
    fn create<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [EntryId],
        expiration: &'a ShareExpiration,
        password: bool,
    ) -> ShareFuture<'a, CreatedShare> {
        Box::pin(async move { self.share_create(ids, expiration, password).await })
    }
    fn list<'a>(
        &'a self,
        _account: &'a AccountScope,
        query: &'a ShareListQuery,
    ) -> ShareFuture<'a, ShareListPage> {
        Box::pin(async move { self.share_list(query).await })
    }
    fn get<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a ShareId,
    ) -> ShareFuture<'a, ShareDetail> {
        Box::pin(async move { self.share_get(id).await })
    }
    fn update<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a ShareId,
        expiration: &'a ShareExpiration,
    ) -> ShareFuture<'a, ShareDetail> {
        Box::pin(async move { self.share_update(id, expiration).await })
    }
    fn revoke<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [ShareId],
    ) -> ShareFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move { self.share_revoke(ids).await })
    }
    fn resolve<'a>(
        &'a self,
        account: &'a AccountScope,
        code: &'a str,
        passcode: Option<&'a str>,
    ) -> ShareFuture<'a, mypikpak_domain::share::ResolveOutcome> {
        Box::pin(async move { self.share_resolve(account, code, passcode).await })
    }
    fn save<'a>(
        &'a self,
        _account: &'a AccountScope,
        code: &'a str,
        passcode: Option<&'a str>,
        ids: &'a [String],
    ) -> ShareFuture<'a, mypikpak_domain::share::SharedSave> {
        Box::pin(async move { self.share_save(code, passcode, ids).await })
    }
    fn browse<'a>(
        &'a self,
        account: &'a AccountScope,
        handle: &'a str,
        parent: Option<&'a EntryId>,
        cursor: Option<&'a str>,
    ) -> ShareFuture<'a, mypikpak_domain::drive::DrivePage> {
        Box::pin(async move { self.share_browse(account, handle, parent, cursor).await })
    }
}

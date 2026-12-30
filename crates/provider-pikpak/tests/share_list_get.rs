#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::{Fake, drive, share_list_body, share_row};
use mypikpak_core::share::ShareRemote;
use mypikpak_domain::{
    error::DomainError,
    session::AccountScope,
    share::{ShareId, ShareListQuery, ShareSort, ShareStatus, ShareStatusFilter},
};
use mypikpak_provider_pikpak::GET_SHARE_PAGE_CAP;
use serde_json::json;

fn scope() -> AccountScope {
    "acct".into()
}

fn query(cursor: Option<&str>, filter: ShareStatusFilter) -> ShareListQuery {
    ShareListQuery {
        cursor: cursor.map(str::to_owned),
        filter,
        sort: ShareSort::Created,
    }
}

#[tokio::test]
async fn list_reads_data_key_and_string_numbers() {
    let fake = Fake::ok(vec![share_list_body(vec![share_row("SH1")], "P1")]);
    let (d, _delays) = drive(fake.clone());
    let page = d
        .list(&scope(), &query(None, ShareStatusFilter::All))
        .await
        .unwrap();
    let requests = fake.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/drive/v1/share/list");
    assert_eq!(
        requests[0].query,
        vec![
            ("limit".to_owned(), "100".to_owned()),
            ("thumbnail_size".to_owned(), "SIZE_SMALL".to_owned())
        ]
    );
    let record = &page.items[0];
    assert_eq!(record.id, ShareId("SH1".into()));
    assert_eq!(record.file_count, Some(2));
    assert_eq!(record.size_bytes, Some(2048));
    assert_eq!(record.view_count, Some(7));
    assert_eq!(record.save_count, Some(3));
    assert_eq!(record.follower_count, Some(1));
    assert_eq!(record.created_at.as_deref(), Some("2026-11-01T00:00:00Z"));
    assert_eq!(
        record.expiration_display_label.as_deref(),
        Some("30天后过期")
    );
    assert_eq!(page.next_cursor.as_deref(), Some("P1"));
}

#[tokio::test]
async fn list_pages_and_rejects_duplicate_tokens() {
    let fake = Fake::ok(vec![
        share_list_body(vec![share_row("SH1")], "P1"),
        share_list_body(vec![share_row("SH2")], "P2"),
        share_list_body(vec![share_row("SH3")], "P2"),
    ]);
    let (d, _delays) = drive(fake.clone());
    let first = d
        .list(&scope(), &query(None, ShareStatusFilter::All))
        .await
        .unwrap();
    let second = d
        .list(&scope(), &query(Some("P1"), ShareStatusFilter::All))
        .await
        .unwrap();
    assert_eq!(first.items[0].id, ShareId("SH1".into()));
    assert_eq!(second.items[0].id, ShareId("SH2".into()));
    let error = d
        .list(&scope(), &query(Some("P2"), ShareStatusFilter::All))
        .await
        .expect_err("a token repeated by the server is an invalid response");
    assert_eq!(error, DomainError::DriveInvalidResponse);
    let requests = fake.requests();
    assert_eq!(
        requests[1].query[2],
        ("page_token".to_owned(), "P1".to_owned())
    );
    assert_eq!(
        requests[2].query[2],
        ("page_token".to_owned(), "P2".to_owned())
    );
}

#[tokio::test]
async fn list_filters_active_and_expired_client_side() {
    let mut expired_by_status = share_row("SH-EXPIRED");
    expired_by_status["share_status"] = json!("EXPIRED");
    expired_by_status["create_time"] = json!("2026-11-03T00:00:00Z");
    // LC-135 R1: the official client never judges an OK share by its countdown.
    let mut countdown_over = share_row("SH-LEFT0");
    countdown_over["expiration_left_seconds"] = json!("0");
    countdown_over["create_time"] = json!("2026-11-02T00:00:00Z");
    let mut revoked = share_row("SH-DELETED");
    revoked["share_status"] = json!("DELETED");
    revoked["create_time"] = json!("2026-11-01T00:00:00Z");
    let mut newest = share_row("SH-OK");
    newest["create_time"] = json!("2026-11-04T00:00:00Z");
    // Input deliberately in the oldest-first order the server may return.
    let rows = vec![
        revoked.clone(),
        countdown_over.clone(),
        expired_by_status.clone(),
        newest.clone(),
    ];
    let fake = Fake::ok(vec![
        share_list_body(rows.clone(), ""),
        share_list_body(rows.clone(), ""),
        share_list_body(rows, ""),
    ]);
    let (d, _delays) = drive(fake.clone());
    let all = d
        .list(&scope(), &query(None, ShareStatusFilter::All))
        .await
        .unwrap();
    assert_eq!(
        all.items.iter().map(|r| r.id.0.clone()).collect::<Vec<_>>(),
        vec![
            "SH-OK".to_owned(),
            "SH-EXPIRED".to_owned(),
            "SH-LEFT0".to_owned(),
            "SH-DELETED".to_owned()
        ]
    );
    assert_eq!(
        all.items.iter().map(|r| r.status).collect::<Vec<_>>(),
        vec![
            ShareStatus::Active,
            ShareStatus::Expired,
            ShareStatus::Active,
            ShareStatus::Deleted
        ]
    );
    let active = d
        .list(&scope(), &query(None, ShareStatusFilter::Active))
        .await
        .unwrap();
    assert_eq!(
        active
            .items
            .iter()
            .map(|r| r.id.0.clone())
            .collect::<Vec<_>>(),
        vec!["SH-OK".to_owned(), "SH-LEFT0".to_owned()]
    );
    let expired = d
        .list(&scope(), &query(None, ShareStatusFilter::Expired))
        .await
        .unwrap();
    assert_eq!(expired.items.len(), 1);
    let counts = all.counts.clone().expect("complete page reports counts");
    assert_eq!((counts.all, counts.active, counts.expired), (4, 2, 1));
    // One server page per list call: three filtered reads, three requests.
    assert_eq!(fake.count(), 3);
}

#[tokio::test]
async fn list_unknown_share_status_keeps_the_row() {
    // PV3-03: in the list only, an unlisted share_status value keeps the
    // row and the status comes from the official countdown (LC-135 R2).
    let mut active = share_row("SH-U1");
    active["share_status"] = json!("SHARE_STATUS_ACTIVE");
    active["create_time"] = json!("2026-11-02T00:00:00Z");
    let mut expired = share_row("SH-U2");
    expired["share_status"] = json!("WHATEVER_UNLISTED");
    expired["expiration_left"] = json!("0");
    expired["expiration_left_seconds"] = json!("0");
    expired["create_time"] = json!("2026-11-01T00:00:00Z");
    let fake = Fake::ok(vec![share_list_body(vec![active, expired], "")]);
    let (d, _delays) = drive(fake.clone());
    let page = d
        .list(&scope(), &query(None, ShareStatusFilter::All))
        .await
        .unwrap();
    assert_eq!(
        page.items
            .iter()
            .map(|r| r.id.0.clone())
            .collect::<Vec<_>>(),
        vec!["SH-U1".to_owned(), "SH-U2".to_owned()]
    );
    assert_eq!(
        page.items.iter().map(|r| r.status).collect::<Vec<_>>(),
        vec![ShareStatus::Active, ShareStatus::Expired]
    );
    let counts = page.counts.clone().expect("complete page reports counts");
    assert_eq!((counts.all, counts.active, counts.expired), (2, 1, 1));
}

#[tokio::test]
async fn forever_share_with_zero_left_seconds_is_active() {
    // PV3-02: a forever share ignores the countdown.
    let mut row = share_row("SH-FOREVER");
    row["expiration_days"] = json!("-1");
    row["expiration_left_seconds"] = json!("0");
    let fake = Fake::ok(vec![share_list_body(vec![row], "")]);
    let (d, _delays) = drive(fake.clone());
    let page = d
        .list(&scope(), &query(None, ShareStatusFilter::All))
        .await
        .unwrap();
    assert_eq!(page.items[0].status, ShareStatus::Active);
    assert_eq!(
        page.items[0].expiration_display_label.as_deref(),
        Some("永久有效")
    );
}

#[tokio::test]
async fn list_counts_only_when_complete() {
    let fake = Fake::ok(vec![
        share_list_body(vec![share_row("SH1")], "P1"),
        share_list_body(vec![share_row("SH2")], ""),
    ]);
    let (d, _delays) = drive(fake.clone());
    let first = d
        .list(&scope(), &query(None, ShareStatusFilter::All))
        .await
        .unwrap();
    assert_eq!(first.counts, None);
    let continuation = d
        .list(&scope(), &query(Some("P1"), ShareStatusFilter::All))
        .await
        .unwrap();
    assert_eq!(continuation.counts, None);
    assert_eq!(continuation.next_cursor, None);
}

#[tokio::test]
async fn get_walks_pages_until_found() {
    let fake = Fake::ok(vec![
        share_list_body(vec![share_row("SH1")], "A"),
        share_list_body(vec![share_row("SH2")], ""),
    ]);
    let (d, _delays) = drive(fake.clone());
    let detail = d.get(&scope(), &ShareId("SH2".into())).await.unwrap();
    assert_eq!(detail.record.id, ShareId("SH2".into()));
    let requests = fake.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[1].query[2],
        ("page_token".to_owned(), "A".to_owned())
    );
}

#[tokio::test]
async fn get_missing_is_not_found() {
    let fake = Fake::ok(vec![share_list_body(vec![share_row("SH1")], "")]);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .get(&scope(), &ShareId("ABSENT".into()))
        .await
        .expect_err("an absent share id is not found");
    assert_eq!(error, DomainError::ShareNotFound);
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn get_page_cap_is_bounded() {
    let responses = (0..GET_SHARE_PAGE_CAP)
        .map(|index| share_list_body(vec![share_row(&format!("SH{index}"))], &format!("T{index}")))
        .collect();
    let fake = Fake::ok(responses);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .get(&scope(), &ShareId("ABSENT".into()))
        .await
        .expect_err("the walk stops at the named page cap");
    assert_eq!(error, DomainError::ShareNotFound);
    assert_eq!(fake.count(), GET_SHARE_PAGE_CAP);
}

#[tokio::test]
async fn get_rejects_cycling_page_tokens() {
    let fake = Fake::ok(vec![
        share_list_body(vec![share_row("SH1")], "A"),
        share_list_body(vec![share_row("SH2")], "A"),
    ]);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .get(&scope(), &ShareId("ABSENT".into()))
        .await
        .expect_err("a token seen before means the server cycles pages");
    assert_eq!(error, DomainError::DriveInvalidResponse);
}

#[test]
fn uxc_c_share_file_kind_parsed() {
    use mypikpak_domain::drive::EntryKind;
    use mypikpak_provider_pikpak::wire::share::{decode_share_list, row_to_record};

    let mut folder = share_row("SH-FOLDER");
    folder["file_kind"] = json!("drive#folder");
    let mut file = share_row("SH-FILE");
    file["file_kind"] = json!("drive#file");
    let missing = share_row("SH-MISSING");
    let mut unknown = share_row("SH-UNKNOWN");
    unknown["file_kind"] = json!("drive#mystery");

    let decoded = decode_share_list(&json!({
        "data": [folder, file, missing, unknown],
        "next_page_token": ""
    }))
    .unwrap();
    let rows = decoded.data.unwrap();
    let kinds: Vec<_> = rows
        .iter()
        .map(|row| row_to_record(row).entry_kind)
        .collect();
    assert_eq!(
        kinds,
        vec![Some(EntryKind::Folder), Some(EntryKind::File), None, None]
    );
}

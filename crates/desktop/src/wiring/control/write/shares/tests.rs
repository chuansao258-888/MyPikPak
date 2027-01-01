use super::super::common::{CollectingSink, test_call};
use super::*;
use mypikpak_domain::{
    control::ControlWrite,
    drive::{BatchItemResult, MutationReceiptId},
    share::ShareStatus,
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct StubShares {
    creates: AtomicUsize,
    saves: AtomicUsize,
    save_unknown: bool,
}

impl SharesContext for StubShares {
    fn resolve_for_write(
        &self,
        _: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        super::super::common::stub_resolve_entry(address, "item.mkv", 1)
    }
    fn list(
        &self,
        _: &str,
        _: ShareListQuery,
    ) -> BoxFuture<'_, Result<ShareListPage, DomainError>> {
        Box::pin(async {
            Ok(ShareListPage {
                items: Vec::new(),
                next_cursor: None,
                counts: None,
                links: Default::default(),
            })
        })
    }
    fn get(&self, _: &str, _: ShareId) -> BoxFuture<'_, Result<ShareDetail, DomainError>> {
        Box::pin(async { Err(DomainError::ShareNotFound) })
    }
    fn create(
        &self,
        _: &str,
        _: &str,
        _: Vec<String>,
        _: ShareExpiration,
        _: bool,
    ) -> BoxFuture<'_, Result<CreatedShare, DomainError>> {
        self.creates.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {
            Ok(CreatedShare {
                record: ShareRecord {
                    id: ShareId("sh-1".to_owned()),
                    name: "item".to_owned(),
                    status: ShareStatus::Active,
                    expiration_display_label: None,
                    status_label: None,
                    created_at: None,
                    modified_at: None,
                    size_bytes: None,
                    view_count: None,
                    save_count: None,
                    follower_count: None,
                    file_count: Some(1),
                    entry_kind: None,
                },
                share_url: "https://example.test/s/secret-link".to_owned(),
                passcode: Some("9876".to_owned()),
            })
        })
    }
    fn resolve(
        &self,
        _: &str,
        _: &str,
        _: Option<String>,
    ) -> BoxFuture<'_, Result<ResolvedShare, DomainError>> {
        Box::pin(async { Err(DomainError::ShareNotFound) })
    }
    fn browse(
        &self,
        _: &str,
        _: &str,
        _: Option<EntryId>,
        _: Option<String>,
    ) -> BoxFuture<'_, Result<DrivePage, DomainError>> {
        Box::pin(async { Err(DomainError::ShareNotFound) })
    }
    fn save(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: Option<String>,
        _: Vec<String>,
        _: SaveTarget,
    ) -> BoxFuture<'_, Result<SavedShare, DomainError>> {
        self.saves.fetch_add(1, Ordering::SeqCst);
        if self.save_unknown {
            Box::pin(async { Err(DomainError::MutationUnknown) })
        } else {
            Box::pin(async {
                Ok(SavedShare {
                    results: vec![BatchItemResult {
                        entry_id: EntryId("f-1".to_owned()),
                        name: "item".to_owned(),
                        outcome: MutationOutcome::Succeeded,
                        final_name: None,
                        code: None,
                        receipt: Some(MutationReceiptId("rcpt-1".to_owned())),
                    }],
                    target_label: "Saved".to_owned(),
                    created_ids: Vec::new(),
                    landed: None,
                    move_failed: false,
                })
            })
        }
    }
    fn pending_receipt(&self, _: &str, _: &str) -> Option<String> {
        Some("rcpt-unknown".to_owned())
    }
}

#[tokio::test]
async fn cli_r18_sharing_without_a_yes_shares_nothing() {
    let ctx = StubShares::default();
    let mut sink = CollectingSink::new();
    let (outcome, _) = run(
        &ctx,
        &test_call(),
        &ControlRequest::ShareCreate {
            write: ControlWrite {
                request_id: "req-sh".to_owned(),
                dry_run: false,
            },
            items: vec!["id:f-1".to_owned()],
            days: None,
            until: None,
            password: false,
            confirmed: false,
        },
        &mut sink,
    )
    .await;
    assert!(matches!(
        outcome,
        ControlOutcome::Error(err) if err.code == ControlErrorCode::ConfirmationRequired
    ));
    assert_eq!(ctx.creates.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn cli_r18_a_share_link_is_in_the_answer_only() {
    let ctx = StubShares::default();
    let mut sink = CollectingSink::new();
    let (outcome, emitted) = run(
        &ctx,
        &test_call(),
        &ControlRequest::ShareCreate {
            write: ControlWrite {
                request_id: "req-sh-ok".to_owned(),
                dry_run: false,
            },
            items: vec!["id:f-1".to_owned()],
            days: Some(7),
            until: None,
            password: true,
            confirmed: true,
        },
        &mut sink,
    )
    .await;
    assert!(matches!(outcome, ControlOutcome::Data(_)));
    assert_eq!(emitted, 1);
    let ControlRow::Share(row) = &sink.rows[0] else {
        panic!("expected share row");
    };
    assert_eq!(
        row.link.as_deref(),
        Some("https://example.test/s/secret-link")
    );
    assert_eq!(format!("{:?}", row.passcode), "Some(***)");
}

#[tokio::test]
async fn cli_r18_saving_a_share_is_submitted_once() {
    let ctx = StubShares {
        save_unknown: true,
        ..Default::default()
    };
    let mut sink = CollectingSink::new();
    let (outcome, _) = run(
        &ctx,
        &test_call(),
        &ControlRequest::ShareSave {
            write: ControlWrite {
                request_id: "req-save".to_owned(),
                dry_run: false,
            },
            link: "https://example.test/s/abc".to_owned(),
            passcode: None,
            ids: vec!["item-1".to_owned()],
            folder: None,
        },
        &mut sink,
    )
    .await;
    assert!(matches!(
        outcome,
        ControlOutcome::Error(err)
            if err.code == ControlErrorCode::OutcomeUnknown
                && err.details == vec!["rcpt-unknown".to_owned()]
    ));
    assert_eq!(ctx.saves.load(Ordering::SeqCst), 1);
}

#[test]
fn cli_r7_the_wiring_revokes_no_share() {
    let source = include_str!("mod.rs");
    assert!(!source.contains(".revoke("));
    assert!(!source.contains("SHARE_REVOKE_OPERATION"));
    assert!(!source.contains("issue_revoke_confirmation"));
}

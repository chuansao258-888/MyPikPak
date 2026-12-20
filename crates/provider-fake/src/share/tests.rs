use mypikpak_core::share::ShareRemote;
use mypikpak_domain::{
    drive::MutationOutcome,
    error::DomainError,
    share::{
        ExternalUnavailableReason, ResolveOutcome, ShareExpiration, ShareId, ShareListQuery,
        ShareSort, ShareStatus, ShareStatusFilter,
    },
};

use super::{FakeShare, ShareScenario};

fn query() -> ShareListQuery {
    ShareListQuery {
        cursor: None,
        filter: ShareStatusFilter::All,
        sort: ShareSort::Created,
    }
}

#[tokio::test]
async fn fixture_is_deterministic_paged_and_account_scoped() {
    let share = FakeShare::new(ShareScenario::ListMixedStatuses);
    let account = "synthetic-a".to_owned();
    let other = "synthetic-b".to_owned();
    let a = share.list(&account, &query()).await.unwrap();
    assert_eq!(a.items.len(), 4);
    assert_eq!(a.counts.as_ref().unwrap().all, 5);
    assert!(
        a.items
            .iter()
            .any(|record| record.status == ShareStatus::Revoked)
    );
    assert!(a.items.iter().any(|record| record.follower_count.is_none()));
    let b = share
        .list(
            &account,
            &ShareListQuery {
                cursor: a.next_cursor.clone(),
                ..query()
            },
        )
        .await
        .unwrap();
    assert_eq!(b.items.len(), 1);
    assert!(b.next_cursor.is_none());
    assert_eq!(
        FakeShare::new(ShareScenario::ListMixedStatuses)
            .list(&account, &query())
            .await
            .unwrap(),
        a
    );
    assert_eq!(
        share.get(&other, &a.items[0].id).await,
        Err(DomainError::ShareNotFound)
    );
    assert_eq!(share.list(&other, &query()).await.unwrap().items.len(), 1);
    assert_eq!(
        share.resolve(&other, "DEMO-a", None).await.unwrap(),
        ResolveOutcome::Unavailable {
            reason: ExternalUnavailableReason::NotFound
        }
    );
}

#[tokio::test]
async fn fake_preserves_revoked_and_expired_states_and_reports_partial_revoke() {
    let share = FakeShare::new(ShareScenario::RevokePartialFail);
    let account = "synthetic-a".to_owned();
    for id in ["fixture-share-b", "fixture-share-c"] {
        assert_eq!(
            share
                .update(&account, &ShareId(id.into()), &ShareExpiration::Forever)
                .await,
            Err(DomainError::ShareNotFound)
        );
    }
    let first = ShareId("fixture-share-a".into());
    let second = ShareId("fixture-share-d".into());
    let results = share
        .revoke(&account, &[first.clone(), second.clone()])
        .await
        .unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(results[1].outcome, MutationOutcome::Failed);
    assert_eq!(
        share.get(&account, &first).await.unwrap().record.status,
        ShareStatus::Revoked
    );
    assert_eq!(
        share.get(&account, &second).await.unwrap().record.status,
        ShareStatus::Active
    );
    assert_eq!(
        share
            .list(&account, &query())
            .await
            .unwrap()
            .counts
            .unwrap()
            .all,
        4
    );
}

#[tokio::test]
async fn fake_create_and_update_round_trip_all_expiration_variants() {
    use mypikpak_domain::{drive::EntryId, share::SharePresetDays, time::CalendarDate};

    let share = FakeShare::new(ShareScenario::ListMixedStatuses);
    let account = "synthetic-a".to_owned();
    let variants = [
        (ShareExpiration::Forever, "永久有效"),
        (
            ShareExpiration::Preset {
                days: SharePresetDays::Seven,
            },
            "7天后过期",
        ),
        (
            ShareExpiration::Preset {
                days: SharePresetDays::Fourteen,
            },
            "14天后过期",
        ),
        (
            ShareExpiration::Preset {
                days: SharePresetDays::Thirty,
            },
            "30天后过期",
        ),
        (
            ShareExpiration::Custom {
                date: CalendarDate::new(2026, 12, 15),
            },
            "2026年12月15日",
        ),
    ];
    for (expiration, expected_label) in variants {
        let created = share
            .create(
                &account,
                &[EntryId("fixture-video-1".into())],
                &expiration,
                false,
            )
            .await
            .unwrap();
        assert_eq!(
            created.record.expiration_display_label.as_deref(),
            Some(expected_label)
        );
        let updated = share
            .update(&account, &created.record.id, &expiration)
            .await
            .unwrap();
        assert_eq!(
            updated.record.expiration_display_label.as_deref(),
            Some(expected_label)
        );
    }
}

#[test]
fn synthetic_share_fixture_loads_every_row() {
    use super::fixtures::SHARES;
    use mypikpak_core::sync;
    let api = FakeShare::new(ShareScenario::default());
    let records: usize = sync::lock(&api.accounts)
        .values()
        .map(|shares| shares.records.len())
        .sum();
    assert_eq!(records, SHARES.lines().count(), "every share row must load");
}

#[test]
fn synthetic_external_share_rows_are_well_formed() {
    use super::{fixtures::EXTERNAL, helpers::number};
    for row in EXTERNAL.lines() {
        let columns: Vec<_> = row.split('\t').collect();
        assert_eq!(columns.len(), 4, "{row}");
        assert!(
            columns[3].is_empty() || number(columns[3]).is_some(),
            "{row}"
        );
    }
}

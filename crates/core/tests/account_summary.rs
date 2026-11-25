mod settings_common;

use std::sync::{Arc, Mutex};

use mypikpak_core::{
    account::{
        AccountFuture, AccountRemote, AccountService, RemoteAccountSummary, SUMMARY_OPERATION,
        mask_email, mask_phone,
    },
    capability::{AdapterKind, CapabilityService},
    session::{LOGIN_OPERATION, SessionService},
};
use mypikpak_domain::{
    account::{AccountIntegrations, AccountQuota},
    error::DomainError,
    session::AccountScope,
    settings::SecretText,
};
use settings_common::{CATALOG, MemAuth, MemCredStore, login_session, with_timeout};

#[derive(Default)]
struct MemAccountRemote {
    next: Mutex<Option<Result<RemoteAccountSummary, DomainError>>>,
}

impl AccountRemote for MemAccountRemote {
    fn get_summary<'a>(&'a self, _: &'a AccountScope) -> AccountFuture<'a, RemoteAccountSummary> {
        Box::pin(async move {
            self.next.lock().unwrap().take().unwrap_or_else(|| {
                Ok(RemoteAccountSummary {
                    tier_label: Some("Premium".to_owned()),
                    password_set: Some(true),
                    raw_phone: Some(SecretText::new("+8613800138042")),
                    raw_email: Some(SecretText::new("alice@example.com")),
                    facebook_label: Some("FB-Secret-User".to_owned()),
                    integrations: AccountIntegrations {
                        webdav: Some("只读".to_owned()),
                        mcp: Some("未连接".to_owned()),
                        third_party: Some("0".to_owned()),
                        access_tokens: Some("1".to_owned()),
                    },
                    quota: Some(AccountQuota {
                        space_used_bytes: Some(2_048),
                        space_total_bytes: Some(10_240),
                        transfer_quota_used_bytes: Some(512),
                        transfer_quota_total_bytes: None,
                    }),
                })
            })
        })
    }
}

#[test]
fn masking_table_handles_cjk_empty_one_char_and_missing_at() {
    assert_eq!(mask_email(""), None);
    assert_eq!(mask_email("   "), None);
    assert_eq!(mask_email("a"), Some("***".to_owned()));
    assert_eq!(mask_email("no-at-sign"), Some("***".to_owned()));
    assert_eq!(
        mask_email("@example.com"),
        Some("***@example.com".to_owned())
    );
    assert_eq!(
        mask_email("a@example.com"),
        Some("***@example.com".to_owned())
    );
    assert_eq!(
        mask_email("ab@example.com"),
        Some("a***@example.com".to_owned())
    );
    assert_eq!(
        mask_email("alice@example.com"),
        Some("a***@example.com".to_owned())
    );
    assert_eq!(
        mask_email("张@example.com"),
        Some("***@example.com".to_owned())
    );
    assert_eq!(
        mask_email("张三@example.com"),
        Some("张***@example.com".to_owned())
    );
    assert_eq!(mask_email("alice@"), Some("***".to_owned()));

    assert_eq!(mask_phone(""), None);
    assert_eq!(mask_phone("1"), Some("***".to_owned()));
    assert_eq!(mask_phone("12"), Some("***".to_owned()));
    assert_eq!(mask_phone("中文"), Some("***".to_owned()));
    assert_eq!(mask_phone("123"), Some("***23".to_owned()));
    assert_eq!(mask_phone("+8613800138042"), Some("***42".to_owned()));
}

#[tokio::test]
async fn account_summary_with_capability_off_returns_none_never_zero() {
    let capability =
        Arc::new(CapabilityService::new(CATALOG, &[(LOGIN_OPERATION, AdapterKind::Fake)]).unwrap());
    let auth = Arc::new(MemAuth::default());
    let creds = Arc::new(MemCredStore::default());
    let session = Arc::new(SessionService::new(
        "test".into(),
        Arc::clone(&capability),
        Some(auth.clone()),
        creds,
    ));
    let service = AccountService::new(
        capability,
        Arc::clone(&session),
        Some(Arc::new(MemAccountRemote::default())),
    );

    let sid = login_session(&session, &auth, "synthetic-a").await;
    let summary = with_timeout(service.get_security_summary(&sid))
        .await
        .unwrap();

    assert_eq!(summary.account_label, "Label-synthetic-a");
    assert!(!summary.summary_available);
    assert_eq!(summary.tier_label, None);
    assert_eq!(summary.password_set, None);
    assert_eq!(summary.phone_masked, None);
    assert_eq!(summary.email_masked, None);
    assert_eq!(summary.facebook_label, None);
    assert_eq!(summary.integrations, AccountIntegrations::default());
    assert_eq!(summary.quota, None);
}

#[tokio::test]
async fn account_summary_masks_raw_secrets_redacts_debug_and_handles_partial_and_unavailable() {
    let capability = Arc::new(
        CapabilityService::new(
            CATALOG,
            &[
                (LOGIN_OPERATION, AdapterKind::Fake),
                (SUMMARY_OPERATION, AdapterKind::Fake),
            ],
        )
        .unwrap(),
    );
    let auth = Arc::new(MemAuth::default());
    let creds = Arc::new(MemCredStore::default());
    let session = Arc::new(SessionService::new(
        "test".into(),
        Arc::clone(&capability),
        Some(auth.clone()),
        creds,
    ));
    let remote = Arc::new(MemAccountRemote::default());
    let service = AccountService::new(capability, Arc::clone(&session), Some(remote.clone()));

    let sid = login_session(&session, &auth, "synthetic-a").await;

    // Full values: raw phone/email masked and redacted from Debug.
    let full = with_timeout(service.get_security_summary(&sid))
        .await
        .unwrap();
    assert!(full.summary_available);
    assert_eq!(full.tier_label.as_deref(), Some("Premium"));
    assert_eq!(full.password_set, Some(true));
    assert_eq!(full.phone_masked.as_deref(), Some("***42"));
    assert_eq!(full.email_masked.as_deref(), Some("a***@example.com"));
    assert_eq!(full.facebook_label.as_deref(), Some("FB-Secret-User"));
    assert_eq!(full.integrations.webdav.as_deref(), Some("只读"));
    assert_eq!(
        full.quota.as_ref().unwrap().transfer_quota_total_bytes,
        None
    );

    let debug_out = format!("{full:?}");
    assert!(!debug_out.contains("13800138042"));
    assert!(!debug_out.contains("alice@example.com"));
    assert!(!debug_out.contains("FB-Secret-User"));

    // Partial values: missing fields stay None.
    *remote.next.lock().unwrap() = Some(Ok(RemoteAccountSummary {
        tier_label: Some("Free".to_owned()),
        password_set: None,
        raw_phone: None,
        raw_email: Some(SecretText::new("张@example.com")),
        facebook_label: None,
        integrations: AccountIntegrations {
            webdav: Some("只读".to_owned()),
            mcp: None,
            third_party: None,
            access_tokens: None,
        },
        quota: None,
    }));
    let partial = with_timeout(service.get_security_summary(&sid))
        .await
        .unwrap();
    assert!(partial.summary_available);
    assert_eq!(partial.password_set, None);
    assert_eq!(partial.phone_masked, None);
    assert_eq!(partial.email_masked.as_deref(), Some("***@example.com"));
    assert_eq!(partial.quota, None);

    // Unavailable from remote -> summary_available = false, all optional fields None.
    *remote.next.lock().unwrap() = Some(Err(DomainError::UnsupportedCapability));
    let unavail = with_timeout(service.get_security_summary(&sid))
        .await
        .unwrap();
    assert!(!unavail.summary_available);
    assert_eq!(unavail.account_label, "Label-synthetic-a");
    assert_eq!(unavail.quota, None);

    // Session fence.
    assert_eq!(
        with_timeout(service.get_security_summary("wrong-session")).await,
        Err(DomainError::SessionChanged)
    );
}

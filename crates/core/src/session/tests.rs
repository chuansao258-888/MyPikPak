use super::*;
use tokio::sync::oneshot;

type SaveGate = (oneshot::Sender<()>, oneshot::Receiver<()>);

#[derive(Default)]
struct PausedStore {
    gate: Mutex<Option<SaveGate>>,
    stored: Mutex<Option<StoredCredential>>,
    writes: Mutex<Vec<&'static str>>,
}

impl CredentialStore for PausedStore {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        Box::pin(async { Ok(crate::shared::sync::lock(&self.stored).clone()) })
    }

    fn save<'a>(&'a self, credential: &'a StoredCredential) -> PortResult<'a, ()> {
        Box::pin(async move {
            let gate = crate::shared::sync::lock(&self.gate).take();
            if let Some((entered, release)) = gate {
                entered.send(()).unwrap();
                release.await.unwrap();
            }
            *crate::shared::sync::lock(&self.stored) = Some(credential.clone());
            crate::shared::sync::lock(&self.writes).push("save");
            Ok(())
        })
    }

    fn clear(&self) -> PortResult<'_, ()> {
        Box::pin(async {
            *crate::shared::sync::lock(&self.stored) = None;
            crate::shared::sync::lock(&self.writes).push("clear");
            Ok(())
        })
    }

    fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
        Box::pin(async { Ok(None) })
    }

    fn write_revocation<'a>(&'a self, _: &'a AccountScope) -> PortResult<'a, ()> {
        Box::pin(async { unreachable!("clear succeeds in this scenario") })
    }

    fn remove_revocation(&self) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn revoked_restore_save_is_compensated_before_later_writes() {
    let (entered, pause) = oneshot::channel();
    let (release, released) = oneshot::channel();
    let store = Arc::new(PausedStore {
        gate: Mutex::new(Some((entered, released))),
        ..Default::default()
    });
    let catalog = include_str!("../../../../specs/providers/pikpak/catalog.json");
    let capability = Arc::new(CapabilityService::new(catalog, &[]).unwrap());
    let service = SessionService::new("test".into(), capability, None, store.clone());
    let mut events = service.observe_commits();
    assert_eq!(
        events.recv().await.unwrap().projection.phase,
        SessionPhase::SignedOut
    );
    let verified = StoredCredential {
        account_scope: "synthetic-a".into(),
        account_label: "A".into(),
        access_token: "synthetic-access".into(),
        refresh_token: "synthetic-rotated-refresh".into(),
    };
    let commit = service.commit_restore(0, verified.clone());
    let revoke = async {
        pause.await.unwrap();
        // Public logout waits at initialization; invoke its memory mutation to
        // exercise the write fence independently of the public command barrier.
        {
            let mut state = service.state();
            let scope = state.saving.clone().unwrap();
            state.revoke_memory(Some(scope));
        }
        release.send(()).unwrap();
        service.cleanup(1, CleanupMode::Logout(None)).await.unwrap();
    };
    let (result, ()) = tokio::join!(commit, revoke);
    result.unwrap();
    assert!(crate::shared::sync::lock(&store.stored).is_none());
    assert_eq!(*crate::shared::sync::lock(&store.writes), ["save", "clear"]);
    assert_eq!(
        events.recv().await.unwrap().projection.phase,
        SessionPhase::SignedOut
    );
    assert_eq!(
        events.recv().await.unwrap().projection.phase,
        SessionPhase::SignedOut
    );
    assert!(events.receiver.try_recv().is_err());

    let newer = StoredCredential {
        account_scope: "synthetic-b".into(),
        ..verified.clone()
    };
    service.commit_restore(1, newer).await.unwrap();
    service.commit_restore(0, verified).await.unwrap();
    assert_eq!(
        crate::shared::sync::lock(&store.stored)
            .as_ref()
            .unwrap()
            .account_scope,
        "synthetic-b"
    );
    assert_eq!(
        *crate::shared::sync::lock(&store.writes),
        ["save", "clear", "save"]
    );
}

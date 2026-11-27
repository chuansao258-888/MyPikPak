use std::sync::{Arc, OnceLock};

use mypikpak_core::session::SessionService;
use mypikpak_provider_pikpak::{
    ApiTransport,
    transport::{GateFuture, GatedApiTransport, RestoreGate},
};

struct SessionRestoreGate {
    session: Arc<OnceLock<Arc<SessionService>>>,
}

impl RestoreGate for SessionRestoreGate {
    fn wait_ready(&self) -> GateFuture<'_> {
        Box::pin(async move {
            let Some(session) = self.session.get() else {
                return false;
            };
            session.wait_restored().await.is_ok()
        })
    }
}

pub(super) fn wrap_api_transport(
    inner: Arc<dyn ApiTransport>,
) -> (Arc<OnceLock<Arc<SessionService>>>, Arc<dyn ApiTransport>) {
    let session = Arc::new(OnceLock::new());
    let gate: Arc<dyn RestoreGate> = Arc::new(SessionRestoreGate {
        session: Arc::clone(&session),
    });
    let transport: Arc<dyn ApiTransport> = Arc::new(GatedApiTransport::new(inner, gate));
    (session, transport)
}

use std::sync::Arc;

use mypikpak_domain::playback::SessionKey;
use tokio::{sync::watch, task::JoinHandle};

use super::{PlaybackService, session::SessionRecord};

pub(super) struct RetireSlot {
    key: SessionKey,
    completion: watch::Receiver<bool>,
    _handle: JoinHandle<()>,
}

impl SessionRecord {
    pub(super) async fn wait_for_retirement(&self) {
        let completion = crate::shared::sync::lock(&self.retire)
            .as_ref()
            .map(|slot| (slot.key.clone(), slot.completion.clone()));
        if let Some((key, mut completion)) = completion
            && completion.wait_for(|done| *done).await.is_err()
        {
            let mut slot = crate::shared::sync::lock(&self.retire);
            if slot.as_ref().is_some_and(|slot| slot.key == key) {
                *slot = None;
            }
        }
    }
}

impl PlaybackService {
    pub(super) fn retire_controller(&self, record: &Arc<SessionRecord>, key: &SessionKey) {
        let mut slot = crate::shared::sync::lock(&record.retire);
        let old_key = key.clone();
        let controller = self.controller.clone();
        let diag = self.diag.clone();
        let record = Arc::downgrade(record);
        let (done, completion) = watch::channel(false);
        let handle = self.tasks.spawn(
            "playback.retire",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let _ = controller.release_once(&old_key).await;
                diag.switch_old_released(&old_key.window_label.0);
                if let Some(record) = record.upgrade() {
                    let mut slot = crate::shared::sync::lock(&record.retire);
                    if slot.as_ref().is_some_and(|slot| slot.key == old_key) {
                        *slot = None;
                    }
                }
                done.send_replace(true);
            },
        );
        *slot = Some(RetireSlot {
            key: key.clone(),
            completion,
            _handle: handle,
        });
    }
}

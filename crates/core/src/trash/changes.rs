use mypikpak_domain::session::AccountScope;
use tokio::sync::mpsc;

use crate::limits::DRIVE_CHANGE_CHANNEL_CAPACITY;

use super::TrashService;

/// The trash of one account changed. Deliberately contains no row metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashChange {
    pub account_scope: AccountScope,
}

pub(in crate::trash) struct TrashChangeSubscriber {
    sender: mpsc::Sender<TrashChange>,
}

impl TrashService {
    /// Subscribe to account-scoped trash changes (CLI-R13).
    // reuse-ignore: TrashService change stream; search uses subscribe_drive_changes
    pub fn subscribe_changes(&self) -> mpsc::Receiver<TrashChange> {
        let (sender, receiver) = mpsc::channel(DRIVE_CHANGE_CHANNEL_CAPACITY);
        crate::shared::sync::lock(&self.change_subscribers).push(TrashChangeSubscriber { sender });
        receiver
    }

    pub(in crate::trash) fn publish_change(&self, account_scope: AccountScope) {
        let change = TrashChange { account_scope };
        crate::shared::sync::lock(&self.change_subscribers).retain(|subscriber| {
            match subscriber.sender.try_send(change.clone()) {
                Ok(()) | Err(mpsc::error::TrySendError::Full(_)) => true,
                Err(mpsc::error::TrySendError::Closed(_)) => false,
            }
        });
    }
}

use std::sync::Mutex;

use mypikpak_core::sync;
use tokio::sync::oneshot;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum DriveScenario {
    #[default]
    Normal,
    RootFailOnce,
    AppendFailOnce,
    DetailsFailOnce,
    DuplicateCursor,
    CircularCursor,
    WriteNameConflict,
    WritePartialFail,
    WriteTimeoutUnknown,
    WriteTimeoutLost,
    WriteLateResponse,
    WriteParentVanished,
    FacetEmpty,
    FacetDuplicateCursor,
    DuplicateGroups,
}

pub struct WriteGate {
    pub entered: oneshot::Receiver<()>,
    pub release: oneshot::Sender<()>,
}

/// Where a fake parks the far ends of an armed [`WriteGate`].
pub(crate) type GateSlot = Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>;

impl WriteGate {
    pub(crate) fn arm(slot: &GateSlot) -> Self {
        let (entered, observed) = oneshot::channel();
        let (release, resumed) = oneshot::channel();
        *sync::lock(slot) = Some((entered, resumed));
        Self {
            entered: observed,
            release,
        }
    }
}

#[derive(Default, PartialEq, Eq)]
pub(super) enum TimeoutOnce {
    #[default]
    Inactive,
    Applied,
    Lost,
}

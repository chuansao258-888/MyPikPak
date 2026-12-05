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

#[derive(Default, PartialEq, Eq)]
pub(super) enum TimeoutOnce {
    #[default]
    Inactive,
    Applied,
    Lost,
}

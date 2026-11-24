#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum TrashScenario {
    #[default]
    Normal,
    TrashTwoPagesSeven,
    TrashRestoreParentMissing,
    TrashScopeMutatesDuringConfirm,
    TrashDeletePartialFail,
    TrashEmptyTimeout,
    TrashLateResponse,
}

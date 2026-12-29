#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShareScenario {
    #[default]
    CreateOk,
    CreateWithPasscode,
    ListMixedStatuses,
    UpdateOk,
    UpdateRejectedOnExpired,
    RevokeOk,
    RevokePartialFail,
    CreateTimeoutUnknown,
    UpdateTimeoutUnknown,
    SavePartialFail,
    SaveNoMap,
    SaveTimeoutUnknown,
    ResolveOk,
    ResolvePasscodeRequired,
    ResolveExpired,
    ResolveRevoked,
    ResolveNotFound,
    SessionSwitchDuringLateResponse,
}

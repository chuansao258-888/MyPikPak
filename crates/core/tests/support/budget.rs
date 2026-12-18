//! Shared wall-clock budget scaling for CI (one entry point).
//!
//! Developer machines keep the exact local budget. On GitHub Actions
//! (`GITHUB_ACTIONS=true`, a slower 2-vCPU runner) the budget is multiplied
//! by 3. Callers print the measured value alongside every budget check.

use std::time::Duration;

const CI_BUDGET_MULTIPLIER: u32 = 3;

pub fn budget(local: Duration) -> Duration {
    if std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true") {
        local * CI_BUDGET_MULTIPLIER
    } else {
        local
    }
}

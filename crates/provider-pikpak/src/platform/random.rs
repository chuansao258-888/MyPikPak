//! The provider's single CSPRNG entry point (BE-R7).

/// Fills `bytes` from the OS CSPRNG (OAuth state, challenge state).
pub fn fill(bytes: &mut [u8]) -> Result<(), ()> {
    getrandom::getrandom(bytes).map_err(|_| ())
}

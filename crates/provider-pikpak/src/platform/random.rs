//! The provider's single CSPRNG entry point (BE-R7).

/// The OS CSPRNG refused to fill the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RandomUnavailable;

/// Fills `bytes` from the OS CSPRNG (OAuth state, challenge state).
pub fn fill(bytes: &mut [u8]) -> Result<(), RandomUnavailable> {
    getrandom::getrandom(bytes).map_err(|_| RandomUnavailable)
}

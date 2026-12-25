//! LUP L2 (lane U2) puts the real pace here: `gate.rs` (refusal backoff,
//! probing) and `quota.rs` (ratelimit headers). Until then the engine asks
//! this gate before the next upload leaves the queue and it is always open;
//! every `pace` answer is `open`.

/// The engine asks the gate before it takes the next upload out of the queue
/// (LUP-B20/B22). A closed gate holds no slot and no worker.
pub trait UploadGate: Send + Sync {
    fn pass(&self) -> bool;
}

/// The always-open gate of lane U1.
pub struct AlwaysOpenGate;

impl UploadGate for AlwaysOpenGate {
    fn pass(&self) -> bool {
        true
    }
}

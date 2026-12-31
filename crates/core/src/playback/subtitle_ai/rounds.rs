//! SAI-R5: which piece of the film comes next. 60 s from the position, then
//! 3 min, then 10 min each up to the end, then the part before.

/// A stretch of the film, in the time of the film.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub start_ms: u64,
    pub length_ms: u64,
}

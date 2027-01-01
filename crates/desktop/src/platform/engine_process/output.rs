//! The output of a program: read all the time so that it never blocks on a full
//! pipe, and only the last part of it kept.

use crate::limits::{SAI_ENGINE_OUTPUT_KEEP_BYTES, SAI_PIPE_BUFFER_BYTES};
use mypikpak_core::sync::lock;
use std::{
    collections::VecDeque,
    io::Read,
    sync::{Arc, Mutex},
};

#[derive(Clone, Default)]
pub(super) struct Tail(Arc<Mutex<Kept>>);

#[derive(Default)]
struct Kept {
    bytes: VecDeque<u8>,
    cut: bool,
}

impl Tail {
    /// Reads until the last holder of the pipe has ended.
    pub(super) fn drain(&self, mut pipe: impl Read) {
        let mut buffer = vec![0u8; SAI_PIPE_BUFFER_BYTES];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => self.push(&buffer[..read], SAI_ENGINE_OUTPUT_KEEP_BYTES),
            }
        }
    }

    fn push(&self, bytes: &[u8], keep: usize) {
        let mut kept = lock(&self.0);
        kept.bytes.extend(bytes);
        let over = kept.bytes.len().saturating_sub(keep);
        if over > 0 {
            kept.bytes.drain(..over);
            kept.cut = true;
        }
    }

    /// The bytes kept and whether earlier ones were dropped.
    pub(super) fn snapshot(&self) -> (Vec<u8>, bool) {
        let kept = lock(&self.0);
        (kept.bytes.iter().copied().collect(), kept.cut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sai_r9_the_output_kept_of_an_engine_has_an_upper_size() {
        let tail = Tail::default();
        tail.push(b"abc", 4);
        assert_eq!(tail.snapshot(), (b"abc".to_vec(), false));
        tail.push(b"defg", 4);
        assert_eq!(tail.snapshot(), (b"defg".to_vec(), true));
    }
}

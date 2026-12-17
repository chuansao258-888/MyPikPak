//! Pure id/tag formatting (BE-R7). Entropy is injected by the caller; the
//! domain module never reads a clock or RNG.

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;
const PART_SEPARATOR: u8 = 0x1f;

fn write_bytes(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

/// Deterministic tag derived from injected entropy `bytes` and string `parts`,
/// formatted as the legacy `random_tag` did: 16 lowercase hex digits. The
/// legacy writers (`core::cloud::state`, `core::transfers::state`) hashed
/// each part followed by `0x1f`; this keeps that part framing and mixes the
/// supplied bytes first.
pub fn format_tag(bytes: &[u8], parts: &[&str]) -> String {
    let mut hash = FNV_OFFSET_BASIS;
    write_bytes(&mut hash, bytes);
    hash ^= u64::from(PART_SEPARATOR);
    hash = hash.wrapping_mul(FNV_PRIME);
    for part in parts {
        write_bytes(&mut hash, part.as_bytes());
        hash ^= u64::from(PART_SEPARATOR);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("{hash:016x}")
}

/// Legacy public name for [`format_tag`].
pub use self::format_tag as random_tag;

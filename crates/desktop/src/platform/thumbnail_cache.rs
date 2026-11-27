use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use mypikpak_core::thumbnails::{ThumbnailCacheStore, normalize_modified_at};
use mypikpak_domain::error::DomainError;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Account-scoped persistent LRU disk cache for thumbnail bytes.
///
/// Layout: `<root>/thumbnails/<sha256(account)>/<sha256(entry_id + "\0" + normalised_modified_at)>`
/// (R59-F C1: the modified time is normalised to UTC epoch milliseconds so the
/// same instant caches under one key regardless of `Z` / `+08:00` spelling).
#[derive(Clone, Debug)]
pub struct DiskThumbnailCache {
    root: PathBuf,
    cap_bytes: u64,
}

impl DiskThumbnailCache {
    pub fn new(app_data_dir: PathBuf, cap_bytes: u64) -> Self {
        Self {
            root: app_data_dir.join("thumbnails"),
            cap_bytes,
        }
    }

    fn account_dir(&self, account_id: &str) -> PathBuf {
        self.root.join(sha256_hex(account_id.as_bytes()))
    }

    fn entry_path(&self, account_id: &str, entry_id: &str, modified_at: Option<&str>) -> PathBuf {
        let modified = normalize_modified_at(modified_at);
        let mut key_bytes =
            Vec::with_capacity(entry_id.len() + 1 + modified.as_ref().map_or(0, String::len));
        key_bytes.extend_from_slice(entry_id.as_bytes());
        key_bytes.push(0);
        if let Some(modified) = &modified {
            key_bytes.extend_from_slice(modified.as_bytes());
        }
        self.account_dir(account_id).join(sha256_hex(&key_bytes))
    }

    fn evict_if_needed(&self) {
        let Ok(accounts) = fs::read_dir(&self.root) else {
            return;
        };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        let mut total: u64 = 0;
        for acct in accounts.flatten() {
            let Ok(entries) = fs::read_dir(acct.path()) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('.'))
                {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                let size = meta.len();
                let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
                total = total.saturating_add(size);
                files.push((mtime, size, path));
            }
        }
        if total <= self.cap_bytes {
            return;
        }
        files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
        for (_, size, path) in files {
            if total <= self.cap_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(size);
            }
        }
    }
}

impl ThumbnailCacheStore for DiskThumbnailCache {
    fn get(&self, account_id: &str, entry_id: &str, modified_at: Option<&str>) -> Option<Vec<u8>> {
        let path = self.entry_path(account_id, entry_id, modified_at);
        let bytes = fs::read(&path).ok()?;
        if bytes.is_empty() {
            return None;
        }
        if let Ok(file) = fs::OpenOptions::new().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(bytes)
    }

    fn contains(&self, account_id: &str, entry_id: &str, modified_at: Option<&str>) -> bool {
        self.entry_path(account_id, entry_id, modified_at).is_file()
    }

    fn put(&self, account_id: &str, entry_id: &str, modified_at: Option<&str>, bytes: &[u8]) {
        if bytes.is_empty() || self.cap_bytes == 0 {
            return;
        }
        let dir = self.account_dir(account_id);
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        let target = self.entry_path(account_id, entry_id, modified_at);
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".tmp-{}-{seq}", std::process::id()));
        let write_ok = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp)
            .and_then(|mut file| {
                file.write_all(bytes)?;
                file.flush()
            })
            .is_ok();
        if !write_ok {
            let _ = fs::remove_file(&tmp);
            return;
        }
        if fs::rename(&tmp, &target).is_err() {
            let _ = fs::remove_file(&target);
            if fs::rename(&tmp, &target).is_err() {
                let _ = fs::remove_file(&tmp);
                return;
            }
        }
        self.evict_if_needed();
    }

    fn clear_account(&self, account_id: &str) -> Result<u64, DomainError> {
        let dir = self.account_dir(account_id);
        if !dir.exists() {
            return Ok(0);
        }
        let freed = dir_bytes(&dir);
        fs::remove_dir_all(&dir).map_err(|_| DomainError::StorageFailed)?;
        Ok(freed)
    }

    fn account_bytes(&self, account_id: &str) -> u64 {
        let dir = self.account_dir(account_id);
        if !dir.exists() {
            return 0;
        }
        dir_bytes(&dir)
    }
}

fn dir_bytes(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| entry.metadata().ok())
        .filter(|meta| meta.is_file())
        .map(|meta| meta.len())
        .sum()
}

fn sha256_hex(input: &[u8]) -> String {
    let digest = sha256(input);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(hex_nibble(byte >> 4));
        out.push(hex_nibble(byte & 0x0f));
    }
    out
}

fn hex_nibble(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        _ => (b'a' + (n - 10)) as char,
    }
}

#[rustfmt::skip]
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(input: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = input.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

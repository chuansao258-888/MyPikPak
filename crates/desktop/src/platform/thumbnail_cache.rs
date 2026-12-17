use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use mypikpak_core::thumbnails::{ThumbnailCacheStore, ThumbnailSize, normalize_modified_at};
use mypikpak_domain::error::DomainError;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// `(mtime, size, path)` of one cached file.
type FileStamp = (SystemTime, u64, PathBuf);

/// Cross-account byte accounting for the disk cache (THC-B09).
///
/// `Arc`-wrapped because the detached eviction worker needs a `'static` handle
/// to it; clones of a `DiskThumbnailCache` share one accounting.
#[derive(Debug, Default)]
struct CacheTotals {
    /// `None` = never counted. The first write counts the whole cache once;
    /// later writes move it by a delta instead of rescanning.
    total: Mutex<Option<u64>>,
    /// Single-flight flag: triggers while an eviction is running coalesce.
    evicting: AtomicBool,
    /// Whole-cache directory scans performed (THC-B09 evidence: a `put` must
    /// not scan once the total is counted).
    scans: AtomicU64,
}

/// Clears the single-flight flag when the eviction pass ends.
struct EvictionFlight(Arc<CacheTotals>);

impl Drop for EvictionFlight {
    fn drop(&mut self) {
        self.0.evicting.store(false, Ordering::SeqCst);
    }
}

/// Account-scoped persistent LRU disk cache for thumbnail bytes.
///
/// Layout: `<root>/thumbnails/<sha256(account)>/<sha256(entry_id + "\0" + normalised_modified_at + "\0" + size_tag)>`
/// (R59-F C1: the modified time is normalised to UTC epoch milliseconds so the
/// same instant caches under one key regardless of `Z` / `+08:00` spelling;
/// COL-3g-4: the rendition size is part of the key).
#[derive(Clone, Debug)]
pub struct DiskThumbnailCache {
    root: PathBuf,
    cap_bytes: u64,
    state: Arc<CacheTotals>,
}

impl DiskThumbnailCache {
    pub fn new(app_data_dir: PathBuf, cap_bytes: u64) -> Self {
        Self {
            root: app_data_dir.join("thumbnails"),
            cap_bytes,
            state: Arc::new(CacheTotals::default()),
        }
    }

    fn account_dir(&self, account_id: &str) -> PathBuf {
        self.root.join(sha256_hex(account_id.as_bytes()))
    }

    fn entry_path(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> PathBuf {
        let modified = normalize_modified_at(modified_at);
        let mut key_bytes =
            Vec::with_capacity(entry_id.len() + 1 + modified.as_ref().map_or(0, String::len));
        key_bytes.extend_from_slice(entry_id.as_bytes());
        key_bytes.push(0);
        if let Some(modified) = &modified {
            key_bytes.extend_from_slice(modified.as_bytes());
        }
        key_bytes.push(0);
        key_bytes.extend_from_slice(size.key_tag().as_bytes());
        self.account_dir(account_id).join(sha256_hex(&key_bytes))
    }

    /// The only enumeration of the cache tree: every account directory, every
    /// file (THC-B09). Transient `.tmp-*` writes stay out of the total.
    fn scan(&self) -> (Vec<FileStamp>, u64) {
        self.state.scans.fetch_add(1, Ordering::Relaxed);
        let Ok(accounts) = fs::read_dir(&self.root) else {
            return (Vec::new(), 0);
        };
        let mut files: Vec<FileStamp> = Vec::new();
        let mut total = 0u64;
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
        (files, total)
    }

    /// THC-B09: keeps the total by delta (new size minus replaced size); the
    /// first write counts the tree once instead. Returns whether the cap is
    /// exceeded and an eviction is due.
    fn record_write(&self, added: u64, replaced: u64) -> bool {
        let mut total = mypikpak_core::sync::lock(&self.state.total);
        // The file is already renamed into place, so a first count covers it.
        let next = match *total {
            None => self.scan().1,
            Some(current) => current.saturating_sub(replaced).saturating_add(added),
        };
        *total = Some(next);
        next > self.cap_bytes
    }

    /// THC-B09: one scan, oldest-mtime-first eviction back to `cap_bytes`, then
    /// the total becomes the post-eviction figure.
    fn evict_to_cap(&self) {
        let (mut files, mut total) = self.scan();
        if total > self.cap_bytes {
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
        *mypikpak_core::sync::lock(&self.state.total) = Some(total);
    }

    /// THC-B09: runs one eviction pass on a blocking worker thread; the adapter
    /// owns that thread because it owns the filesystem.
    fn schedule_eviction(&self) {
        if self.state.evicting.swap(true, Ordering::SeqCst) {
            return;
        }
        let cache = self.clone();
        let worker = move || {
            let _flight = EvictionFlight(Arc::clone(&cache.state));
            cache.evict_to_cap();
        };
        let spawned = crate::platform::tasks::registry().spawn_os_thread(
            "mypikpak-thumb-evict",
            crate::platform::tasks::TaskScope::Global,
            worker,
        );
        if spawned.is_err() {
            // No thread available: evict on this one, which is already off the
            // async request path, so the cap still holds.
            let _flight = EvictionFlight(Arc::clone(&self.state));
            self.evict_to_cap();
        }
    }
}

impl ThumbnailCacheStore for DiskThumbnailCache {
    fn get(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> Option<Vec<u8>> {
        let path = self.entry_path(account_id, entry_id, modified_at, size);
        let bytes = fs::read(&path).ok()?;
        if bytes.is_empty() {
            return None;
        }
        if let Ok(file) = fs::OpenOptions::new().write(true).open(&path) {
            let _ = file.set_modified(crate::platform::clock::now_utc());
        }
        Some(bytes)
    }

    fn contains(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> bool {
        self.entry_path(account_id, entry_id, modified_at, size)
            .is_file()
    }

    fn put(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
        bytes: &[u8],
    ) {
        if bytes.is_empty() || self.cap_bytes == 0 {
            return;
        }
        let dir = self.account_dir(account_id);
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        let target = self.entry_path(account_id, entry_id, modified_at, size);
        // THC-B09: one stat of the target for the replaced size, not a scan.
        let replaced = fs::metadata(&target).map(|meta| meta.len()).unwrap_or(0);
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
        if self.record_write(bytes.len() as u64, replaced) {
            self.schedule_eviction();
        }
    }

    fn clear_account(&self, account_id: &str) -> Result<u64, DomainError> {
        let dir = self.account_dir(account_id);
        if !dir.exists() {
            return Ok(0);
        }
        let freed = dir_bytes(&dir);
        fs::remove_dir_all(&dir).map_err(|_| DomainError::StorageFailed)?;
        // THC-B09: the maintained total follows the freed bytes; an uncounted
        // cache stays uncounted (the next write counts the truth).
        let mut total = mypikpak_core::sync::lock(&self.state.total);
        if let Some(current) = *total {
            *total = Some(current.saturating_sub(freed));
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const MODIFIED: &str = "2026-11-01T00:00:00Z";

    fn payload(len: usize) -> Vec<u8> {
        vec![b'x'; len]
    }

    fn maintained_total(cache: &DiskThumbnailCache) -> Option<u64> {
        *cache.state.total.lock().unwrap()
    }

    fn disk_total(cache: &DiskThumbnailCache, accounts: &[&str]) -> u64 {
        accounts.iter().map(|acct| cache.account_bytes(acct)).sum()
    }

    /// THC-B09: one count on the first write, then deltas only.
    #[test]
    fn thc_b09_put_does_not_rescan_cache_directory() {
        let dir = tempfile::tempdir().unwrap();
        let cache = DiskThumbnailCache::new(dir.path().to_path_buf(), 1024 * 1024);
        let entry_bytes = payload(8);

        for index in 0..200 {
            cache.put(
                "acct-a",
                &format!("e{index}"),
                Some(MODIFIED),
                ThumbnailSize::Grid,
                &entry_bytes,
            );
        }

        assert_eq!(
            cache.state.scans.load(Ordering::Relaxed),
            1,
            "THC-B09: only the first write counts the tree; a put never rescans"
        );
        assert_eq!(maintained_total(&cache), Some(200 * 8));
        assert_eq!(cache.account_bytes("acct-a"), 200 * 8);
        assert_eq!(
            cache.get("acct-a", "e7", Some(MODIFIED), ThumbnailSize::Grid),
            Some(entry_bytes.clone())
        );
    }

    /// THC-B09: rewriting a key moves the total by new size minus replaced size.
    #[test]
    fn thc_b09_replacing_entry_adjusts_total_by_delta() {
        let dir = tempfile::tempdir().unwrap();
        let cache = DiskThumbnailCache::new(dir.path().to_path_buf(), 1024);
        let wide = payload(100);
        let narrow = payload(40);
        let back = payload(90);

        cache.put("acct-a", "e1", Some(MODIFIED), ThumbnailSize::Grid, &wide);
        assert_eq!(maintained_total(&cache), Some(100));
        cache.put("acct-a", "e1", Some(MODIFIED), ThumbnailSize::Grid, &narrow);
        assert_eq!(maintained_total(&cache), Some(40), "shrinking by delta");
        cache.put("acct-a", "e1", Some(MODIFIED), ThumbnailSize::Grid, &back);
        assert_eq!(maintained_total(&cache), Some(90), "growing by delta");
        cache.put("acct-b", "e1", Some(MODIFIED), ThumbnailSize::Grid, &narrow);
        assert_eq!(
            maintained_total(&cache),
            Some(130),
            "the cap stays cross-account"
        );

        assert_eq!(
            cache.state.scans.load(Ordering::Relaxed),
            1,
            "replacing an entry costs a stat of the target, never a scan"
        );
        assert_eq!(
            cache.get("acct-a", "e1", Some(MODIFIED), ThumbnailSize::Grid),
            Some(back)
        );
        assert_eq!(disk_total(&cache, &["acct-a", "acct-b"]), 130);
    }

    /// THC-B09: one coalesced background eviction holds the cross-account cap.
    #[test]
    fn thc_b09_eviction_keeps_total_under_cap_across_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let cache = DiskThumbnailCache::new(dir.path().to_path_buf(), 100);
        let accounts = ["acct-a", "acct-b"];
        let chunk = payload(40);

        // 5 x 40 bytes over two accounts against a 100-byte cross-account cap.
        for (acct, entry) in [("acct-a", "a1"), ("acct-b", "b1"), ("acct-a", "a2")] {
            cache.put(acct, entry, Some(MODIFIED), ThumbnailSize::Grid, &chunk);
            std::thread::sleep(Duration::from_millis(20));
        }
        for _ in 0..400 {
            if !cache.state.evicting.load(Ordering::SeqCst)
                && disk_total(&cache, &accounts) <= 100
                && maintained_total(&cache).is_some_and(|total| total <= 100)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(
            !cache.state.evicting.load(Ordering::SeqCst),
            "THC-B09: the eviction worker must finish"
        );
        assert!(
            disk_total(&cache, &accounts) <= 100,
            "THC-B09: bytes on disk stay under the cap, got {}",
            disk_total(&cache, &accounts)
        );
        assert_eq!(
            maintained_total(&cache),
            Some(disk_total(&cache, &accounts)),
            "THC-B09: the total becomes the post-eviction scan figure"
        );
        // Oldest-mtime-first, regardless of which account held it.
        assert!(!cache.contains("acct-a", "a1", Some(MODIFIED), ThumbnailSize::Grid));
        assert!(cache.contains("acct-a", "a2", Some(MODIFIED), ThumbnailSize::Grid));

        for (acct, entry) in [("acct-b", "b2"), ("acct-a", "a3")] {
            cache.put(acct, entry, Some(MODIFIED), ThumbnailSize::Grid, &chunk);
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut settled = false;
        for _ in 0..400 {
            if !cache.state.evicting.load(Ordering::SeqCst)
                && disk_total(&cache, &accounts) <= 100
                && maintained_total(&cache).is_some_and(|total| total <= 100)
            {
                settled = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            settled,
            "THC-B09: eviction stays under the cap across accounts (disk {})",
            disk_total(&cache, &accounts)
        );
        assert!(cache.contains("acct-a", "a3", Some(MODIFIED), ThumbnailSize::Grid));
        assert!(cache.contains("acct-b", "b2", Some(MODIFIED), ThumbnailSize::Grid));

        // clear_account subtracts the freed bytes from the maintained total.
        let before_clear = maintained_total(&cache).unwrap();
        let kept = cache.account_bytes("acct-b");
        let freed = cache.clear_account("acct-a").unwrap();
        assert_eq!(freed, before_clear - kept);
        assert_eq!(maintained_total(&cache), Some(kept));
        assert_eq!(disk_total(&cache, &["acct-a", "acct-b"]), kept);
    }
}

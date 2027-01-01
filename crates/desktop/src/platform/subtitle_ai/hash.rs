//! SHA-256 through Windows CNG, a buffer at a time.

use super::cancellable;
use crate::limits::SAI_FILE_BUFFER_BYTES;
use mypikpak_domain::error::DomainError;
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash,
    BCryptFinishHash, BCryptHashData,
};

pub struct Sha256(BCRYPT_HASH_HANDLE);

impl Sha256 {
    pub fn new() -> Result<Self, DomainError> {
        let mut handle: BCRYPT_HASH_HANDLE = std::ptr::null_mut();
        // SAFETY: the pseudo handle of the algorithm needs no provider; CNG
        // allocates the hash object itself.
        let status = unsafe {
            BCryptCreateHash(
                BCRYPT_SHA256_ALG_HANDLE,
                &mut handle,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
                0,
                0,
            )
        };
        if status < 0 {
            return Err(DomainError::StorageFailed);
        }
        Ok(Self(handle))
    }

    pub fn update(&mut self, bytes: &[u8]) -> Result<(), DomainError> {
        for part in bytes.chunks(SAI_FILE_BUFFER_BYTES) {
            // SAFETY: the pointer and the length are those of the slice.
            let status = unsafe { BCryptHashData(self.0, part.as_ptr(), part.len() as u32, 0) };
            if status < 0 {
                return Err(DomainError::StorageFailed);
            }
        }
        Ok(())
    }

    /// 64 small hexadecimal signs.
    pub fn finish(self) -> Result<String, DomainError> {
        let mut digest = [0u8; 32];
        // SAFETY: the buffer has the length of a SHA-256.
        let status =
            unsafe { BCryptFinishHash(self.0, digest.as_mut_ptr(), digest.len() as u32, 0) };
        if status < 0 {
            return Err(DomainError::StorageFailed);
        }
        Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        // SAFETY: the handle is destroyed once.
        unsafe { BCryptDestroyHash(self.0) };
    }
}

pub fn file_sha256_blocking(path: &Path, cancelled: &AtomicBool) -> Result<String, DomainError> {
    let mut file = std::fs::File::open(path).map_err(|_| DomainError::StorageFailed)?;
    let mut hash = Sha256::new()?;
    let mut buffer = vec![0u8; SAI_FILE_BUFFER_BYTES];
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(DomainError::Cancelled);
        }
        match file.read(&mut buffer) {
            Ok(0) => return hash.finish(),
            Ok(read) => hash.update(&buffer[..read])?,
            Err(_) => return Err(DomainError::StorageFailed),
        }
    }
}

pub async fn file_sha256(path: PathBuf) -> Result<String, DomainError> {
    cancellable(move |cancelled| file_sha256_blocking(&path, cancelled)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[tokio::test]
    async fn sai_r4_the_hash_of_a_file_is_sha_256() {
        let mut hash = Sha256::new().unwrap();
        hash.update(b"a").unwrap();
        hash.update(b"bc").unwrap();
        assert_eq!(hash.finish().unwrap(), ABC);
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("abc");
        std::fs::write(&file, b"abc").unwrap();
        assert_eq!(file_sha256(file.clone()).await.unwrap(), ABC);
        assert_eq!(
            file_sha256_blocking(&file, &AtomicBool::new(true)),
            Err(DomainError::Cancelled)
        );
    }
}

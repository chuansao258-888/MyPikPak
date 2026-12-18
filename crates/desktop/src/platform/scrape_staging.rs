use super::upload_fs::{NativeSources, gcid_bytes, no_redirect, open_checked};
use mypikpak_core::{
    library::ports::{LibraryFuture, StagingPort},
    transfers::state::sanitize_segment,
};
use mypikpak_domain::{error::DomainError, transfers::SourceGrantId};
use sha1::{Digest, Sha1};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

// Reserve before scheduling cleanup. A new stage cannot race the
// startup snapshot, while the first workspace paint never waits for disk GC.
pub(crate) static CLEANUP_GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) struct Staging {
    pub root: PathBuf,
    pub sources: Arc<NativeSources>,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}
fn valid(hash: &str) -> bool {
    hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}
fn checked(root: &Path, hash: &str, name: &str) -> Result<PathBuf, DomainError> {
    if !valid(hash) || sanitize_segment(name).as_deref() != Some(name) {
        return Err(DomainError::InvalidInput);
    }
    Ok(root.join(hash).join(name))
}
fn verified(path: &Path, hash: &str) -> Result<Vec<u8>, DomainError> {
    let mut bytes = vec![];
    let file = open_checked(path)?;
    file.take(12 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| DomainError::SourceUnreadable)?;
    if bytes.len() > 12 * 1024 * 1024 || digest(&bytes) != hash {
        return Err(DomainError::SourceChanged);
    }
    Ok(bytes)
}

impl StagingPort for Staging {
    fn stage<'a>(&'a self, name: &'a str, bytes: Vec<u8>) -> LibraryFuture<'a, String> {
        let root = self.root.clone();
        let name = name.to_owned();
        Box::pin(async move {
            let guard = CLEANUP_GATE.lock().await;
            mypikpak_core::tasks::spawn_blocking(move || {
                let _guard = guard;
                let hash = digest(&bytes);
                let path = checked(&root, &hash, &name)?;
                let dir = root.join(&hash);
                fs::create_dir_all(&dir).map_err(|_| DomainError::FileFailed)?;
                no_redirect(&dir)?;
                if path.exists() {
                    verified(&path, &hash)?;
                } else {
                    let tmp = dir.join(".pending");
                    let mut file =
                        fs::File::create_new(&tmp).map_err(|_| DomainError::FileFailed)?;
                    let result = file.write_all(&bytes).and_then(|_| file.sync_all());
                    drop(file);
                    if result.and_then(|_| fs::rename(&tmp, &path)).is_err() {
                        let _ = fs::remove_file(tmp);
                        return Err(DomainError::FileFailed);
                    }
                }
                Ok(hash)
            })
            .await
            .map_err(|_| DomainError::FileFailed)?
        })
    }
    fn grant<'a>(
        &'a self,
        session: &'a str,
        sha1: &'a str,
        formal: &'a str,
        temp: &'a str,
    ) -> LibraryFuture<'a, SourceGrantId> {
        let sources = self.sources.clone();
        let path = checked(&self.root, sha1, formal);
        let (hash, session, name) = (sha1.to_owned(), session.to_owned(), temp.to_owned());
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                let path = path?;
                // FILE_SHARE_READ pins the verified bytes through fingerprinting.
                let _pin = open_checked(&path)?;
                verified(&path, &hash)?;
                sources.issue_staged(&session, path, name)
            })
            .await
            .map_err(|_| DomainError::FileFailed)?
        })
    }
    fn discard<'a>(&'a self, sha1: &'a str) -> LibraryFuture<'a, ()> {
        let root = self.root.clone();
        let hash = sha1.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                if !valid(&hash) {
                    return;
                }
                let dir = root.join(&hash);
                if let Ok(files) = fs::read_dir(&dir) {
                    for file in files.flatten() {
                        let _ = fs::remove_file(file.path());
                    }
                }
                let _ = fs::remove_dir(&dir);
            })
            .await
            .map_err(|_| DomainError::FileFailed)?;
            Ok(())
        })
    }
}

impl Staging {
    // PikPak lists GCID, not raw SHA-1. Verify both against the staged
    // bytes before telling the resume engine that a temporary upload matches.
    pub fn cloud_sha1(&self, temp: &str, gcid: &str) -> Option<String> {
        let (name, prefix) = temp
            .strip_prefix('.')?
            .strip_suffix(".tmp")?
            .rsplit_once(".mpk-")?;
        if prefix.len() != 12 || gcid.is_empty() {
            return None;
        }
        for item in fs::read_dir(&self.root).ok()?.flatten() {
            let hash = item.file_name().to_string_lossy().into_owned();
            if hash.starts_with(prefix)
                && let Ok(path) = checked(&self.root, &hash, name)
                && let Ok(bytes) = verified(&path, &hash)
                && gcid_bytes(&bytes).eq_ignore_ascii_case(gcid)
            {
                return Some(hash);
            }
        }
        None
    }
}

// Only prune owned digest directories before grants can be issued. An
// incomplete operation in any account pins its bytes through a restart.
pub(crate) fn cleanup(root: &Path, keep: &HashSet<String>) {
    let Ok(dirs) = fs::read_dir(root) else { return };
    for dir in dirs.flatten() {
        let hash = dir.file_name().to_string_lossy().into_owned();
        if !valid(&hash) || keep.contains(&hash) || no_redirect(&dir.path()).is_err() {
            continue;
        }
        if let Ok(files) = fs::read_dir(dir.path()) {
            for file in files.flatten() {
                if file.file_name() == ".pending" || verified(&file.path(), &hash).is_ok() {
                    let _ = fs::remove_file(file.path());
                }
            }
            let _ = fs::remove_dir(dir.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_core::transfers::ports::SourceGrants;
    #[tokio::test]
    async fn lib_b09_staging_grants_and_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let stage = Staging {
            root: dir.path().to_owned(),
            sources: Default::default(),
        };
        stage.sources.select_session(Some("s"));
        assert!(stage.stage("../bad", vec![1]).await.is_err());
        let hash = stage.stage("movie.nfo", vec![1]).await.unwrap();
        let name = format!(".movie.nfo.mpk-{}.tmp", &hash[..12]);
        let first = stage.grant("s", &hash, "movie.nfo", &name).await.unwrap();
        let second = stage.grant("s", &hash, "movie.nfo", &name).await.unwrap();
        assert!(first != second);
        assert_eq!(stage.sources.resolve("s", &first).unwrap().1[0].name, name);
        assert_eq!(
            stage.cloud_sha1(&name, &gcid_bytes(&[1])),
            Some(hash.clone())
        );
        assert!(stage.cloud_sha1(&name, &gcid_bytes(&[2])).is_none());
        cleanup(&stage.root, &HashSet::from([hash.clone()]));
        assert!(stage.root.join(&hash).exists());
        cleanup(&stage.root, &HashSet::new());
        assert!(!stage.root.join(hash).exists());
    }
}
